// SPDX-License-Identifier: GPL-3.0-only

use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::{StreamExt, TryStreamExt};
use tough::{
    Limits, Repository, RepositoryLoader, TargetName, Transport, TransportError,
    TransportErrorKind, TransportStream,
};
use url::Url;

use crate::{Channel, Failure, Release, Version};

const METADATA_LIMIT: u64 = 1024 * 1024;
const ARTIFACT_LIMIT: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, Debug)]
struct Https {
    client: reqwest::Client,
    metadata: Url,
    targets: Url,
    channel: Channel,
    arch: String,
    fixture: bool,
}

impl Https {
    fn is_under(url: &Url, base: &Url) -> bool {
        url.origin() == base.origin()
            && url.path().starts_with(base.path())
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
    }

    fn target_url(&self, url: &Url) -> Option<Url> {
        if !Self::is_under(url, &self.targets) {
            return None;
        }
        if self.fixture {
            return Some(url.clone());
        }
        let component = url.path().strip_prefix(self.targets.path())?;
        if component.is_empty() || component.contains('/') {
            return None;
        }
        let name = if let Some((prefix, name)) = component.split_once('.') {
            if prefix.len() == 64 && prefix.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                name
            } else {
                component
            }
        } else {
            component
        };
        let name = name.strip_prefix("Elaris-")?;
        let (version, platform) = name.split_once("-linux-")?;
        let filename = format!("Elaris-{version}-linux-{platform}");
        let expected = format!("Elaris-{version}-linux-{}.AppImage", self.arch);
        if filename != expected {
            return None;
        }
        let version = version.parse::<Version>().ok()?;
        let release_channel = Channel::classify(&version)?;
        if !self.channel.accepts(release_channel, &version) {
            return None;
        }
        Url::parse(&format!(
            "https://github.com/obliqueco/elaris/releases/download/v{version}/{filename}"
        ))
        .ok()
    }

    fn allowed_redirect(url: &Url) -> bool {
        url.scheme() == "https"
            && url.host_str() == Some("release-assets.githubusercontent.com")
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
    }
}

#[async_trait::async_trait]
impl Transport for Https {
    async fn fetch(&self, url: Url) -> Result<TransportStream, TransportError> {
        let metadata = Self::is_under(&url, &self.metadata);
        let target = Self::is_under(&url, &self.targets);
        let request_url = if metadata {
            Some(url.clone())
        } else {
            self.target_url(&url)
        }
        .ok_or_else(|| {
            TransportError::new(TransportErrorKind::UnsupportedUrlScheme, url.clone())
        })?;
        let limit = if metadata {
            METADATA_LIMIT
        } else if target {
            ARTIFACT_LIMIT
        } else {
            return Err(TransportError::new(
                TransportErrorKind::UnsupportedUrlScheme,
                url,
            ));
        };
        let mut current = request_url;
        let mut followed_redirect = false;
        let response = loop {
            let mut delay = Duration::from_millis(250);
            let mut attempt = 0;
            let response = loop {
                let result = self.client.get(current.clone()).send().await;
                let retryable = match &result {
                    Ok(response) => response.status().is_server_error(),
                    Err(error) => error.is_connect() || error.is_timeout(),
                };
                if !retryable || attempt == 2 {
                    break result.map_err(|error| {
                        TransportError::new_with_cause(
                            TransportErrorKind::Other,
                            url.clone(),
                            error,
                        )
                    })?;
                }
                tokio::time::sleep(delay).await;
                delay *= 2;
                attempt += 1;
            };
            if response.status().is_redirection() {
                if !target || self.fixture || followed_redirect {
                    return Err(TransportError::new(TransportErrorKind::Other, url.clone()));
                }
                let location = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|location| location.to_str().ok())
                    .and_then(|location| current.join(location).ok())
                    .filter(Self::allowed_redirect)
                    .ok_or_else(|| TransportError::new(TransportErrorKind::Other, url.clone()))?;
                current = location;
                followed_redirect = true;
            } else {
                break response;
            }
        };
        match response.status() {
            reqwest::StatusCode::OK => {}
            reqwest::StatusCode::NOT_FOUND => {
                return Err(TransportError::new(TransportErrorKind::FileNotFound, url));
            }
            _ => return Err(TransportError::new(TransportErrorKind::Other, url)),
        }
        if response
            .content_length()
            .is_some_and(|length| length > limit)
        {
            return Err(TransportError::new(TransportErrorKind::Other, url));
        }
        let mut bytes = 0_u64;
        let stream = response.bytes_stream().map(move |chunk| {
            let chunk = chunk.map_err(|error| {
                TransportError::new_with_cause(TransportErrorKind::Other, url.clone(), error)
            })?;
            bytes = bytes.saturating_add(chunk.len() as u64);
            if bytes > limit {
                return Err(TransportError::new(TransportErrorKind::Other, url.clone()));
            }
            Ok(chunk)
        });
        // Reqwest owns a Send but not necessarily Sync response stream. A mutex serializes
        // polling for tough's Sync transport contract without buffering response bytes.
        struct SyncStream<T>(std::sync::Mutex<T>);
        impl<T: futures_util::Stream + Unpin> futures_util::Stream for SyncStream<T> {
            type Item = T::Item;
            fn poll_next(
                self: std::pin::Pin<&mut Self>,
                cx: &mut std::task::Context<'_>,
            ) -> std::task::Poll<Option<Self::Item>> {
                std::pin::Pin::new(self.get_mut().0.get_mut().expect("exclusive stream"))
                    .poll_next(cx)
            }
        }
        Ok(Box::pin(SyncStream(std::sync::Mutex::new(Box::pin(
            stream,
        )))))
    }
}

pub(super) struct Update {
    repo: Repository,
    name: TargetName,
    pub release: Release,
}

fn channel_name(channel: Channel) -> &'static str {
    match channel {
        Channel::Alpha => "alpha",
        Channel::Beta => "beta",
        Channel::Stable => "stable",
    }
}

fn transport_failure(error: &TransportError) -> Failure {
    if std::error::Error::source(error).is_some_and(|cause| cause.is::<tough::error::Error>()) {
        Failure::Verification
    } else {
        Failure::Check
    }
}

pub(super) async fn check(
    root: &[u8],
    base: &str,
    datastore: &Path,
    installed: &Version,
    channel: Channel,
    arch: &str,
) -> Result<Option<Update>, Failure> {
    let base = Url::parse(base).map_err(|_| Failure::Check)?;
    let fixture = cfg!(all(debug_assertions, feature = "linux-updates-test-feed"))
        && base.scheme() == "http"
        && base.host_str() == Some("127.0.0.1");
    if (base.scheme() != "https" && !fixture)
        || base.host_str().is_none()
        || !base.path().ends_with('/')
        || !Https::is_under(&base, &base)
    {
        return Err(Failure::Check);
    }
    let metadata = base.join("metadata/").map_err(|_| Failure::Check)?;
    let targets = base.join("targets/").map_err(|_| Failure::Check)?;
    let client = reqwest::Client::builder()
        .https_only(!fixture)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(30 * 60))
        .build()
        .map_err(|_| Failure::Check)?;
    let repo = RepositoryLoader::new(&root, metadata.clone(), targets.clone())
        .transport(Https {
            client,
            metadata,
            targets,
            channel,
            arch: arch.to_owned(),
            fixture,
        })
        .datastore(datastore)
        .limits(Limits {
            max_root_size: METADATA_LIMIT,
            max_targets_size: METADATA_LIMIT,
            max_snapshot_size: METADATA_LIMIT,
            max_timestamp_size: METADATA_LIMIT,
            max_root_updates: 32,
        })
        .load()
        .await
        .map_err(|error| match error {
            tough::error::Error::Transport { source, .. } => transport_failure(&source),
            _ => Failure::Verification,
        })?;
    Ok(
        select(&repo, installed, channel, arch).map(|(name, release)| Update {
            repo,
            name,
            release,
        }),
    )
}

fn select(
    repo: &Repository,
    installed: &Version,
    channel: Channel,
    arch: &str,
) -> Option<(TargetName, Release)> {
    repo.targets()
        .signed
        .targets_iter()
        .filter_map(|(name, target)| {
            let field = |key| target.custom.get(key)?.as_str();
            let version = field("version")?.parse::<Version>().ok()?;
            let release_channel = Channel::classify(&version)?;
            if target.length == 0
                || target.length > ARTIFACT_LIMIT
                || field("platform")? != "linux"
                || field("architecture")? != arch
                || field("channel")? != channel_name(release_channel)
                || !channel.accepts(release_channel, &version)
                || !version.cmp_precedence(installed).is_gt()
                || name.resolved() != format!("Elaris-{version}-linux-{arch}.AppImage")
            {
                return None;
            }
            Some((
                name.clone(),
                Release {
                    version,
                    channel: release_channel,
                    notes: String::new(),
                    size: Some(target.length),
                },
            ))
        })
        .max_by(|(_, left), (_, right)| left.version.cmp_precedence(&right.version))
}

impl Update {
    pub fn integrity(&self) -> Result<([u8; 32], i64), Failure> {
        let target = self
            .repo
            .targets()
            .signed
            .find_target(&self.name, false)
            .map_err(|_| Failure::Verification)?;
        let hash: &[u8] = &target.hashes.sha256;
        let digest = hash.try_into().map_err(|_| Failure::Verification)?;
        let expiration = [
            self.repo.root().signed.expires,
            self.repo.timestamp().signed.expires,
            self.repo.snapshot().signed.expires,
            self.repo.targets().signed.expires,
        ]
        .into_iter()
        .min()
        .ok_or(Failure::Verification)?
        .as_second();
        Ok((digest, expiration))
    }

    pub async fn stream(
        &self,
        destination: &mut impl Write,
        cancelled: &AtomicBool,
        mut progress: impl FnMut(u64),
    ) -> Result<(), Failure> {
        let expected = self.release.size.ok_or(Failure::Verification)?;
        let stream = self
            .repo
            .read_target(&self.name)
            .await
            .map_err(|_| Failure::Download)?
            .ok_or(Failure::Verification)?;
        futures_util::pin_mut!(stream);
        let mut bytes = 0;
        let mut notified = 0;
        loop {
            if cancelled.load(Ordering::Acquire) {
                return Err(Failure::Download);
            }
            let Some(chunk) = stream.try_next().await.map_err(|_| Failure::Verification)? else {
                break;
            };
            bytes += chunk.len() as u64;
            if bytes > expected {
                return Err(Failure::Verification);
            }
            destination.write_all(&chunk).map_err(|error| {
                if error.kind() == io::ErrorKind::StorageFull {
                    Failure::DiskFull
                } else {
                    Failure::Download
                }
            })?;
            if bytes - notified >= (expected / 100).max(1) || bytes == expected {
                notified = bytes;
                progress(bytes);
            }
        }
        if bytes != expected || cancelled.load(Ordering::Acquire) {
            return Err(Failure::Verification);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn github_transport(channel: Channel, arch: &str) -> Https {
        let base = Url::parse(&format!(
            "https://obliqueco.github.io/elaris/updates/linux/{}/{arch}/",
            channel_name(channel)
        ))
        .unwrap();
        Https {
            client: reqwest::Client::new(),
            metadata: base.join("metadata/").unwrap(),
            targets: base.join("targets/").unwrap(),
            channel,
            arch: arch.to_owned(),
            fixture: false,
        }
    }

    #[test]
    fn github_target_mapping_is_signed_name_scoped_architecture_scoped_and_versioned() {
        let transport = github_transport(Channel::Beta, "aarch64");
        let digest = "0123456789abcdef".repeat(4);
        let beta = Url::parse(&format!("https://obliqueco.github.io/elaris/updates/linux/beta/aarch64/targets/{digest}.Elaris-0.1.0-beta.3-linux-aarch64.AppImage")).unwrap();
        let stable = Url::parse("https://obliqueco.github.io/elaris/updates/linux/beta/aarch64/targets/Elaris-0.1.0-linux-aarch64.AppImage").unwrap();
        assert_eq!(
            transport.target_url(&beta).unwrap().as_str(),
            "https://github.com/obliqueco/elaris/releases/download/v0.1.0-beta.3/Elaris-0.1.0-beta.3-linux-aarch64.AppImage"
        );
        assert_eq!(
            transport.target_url(&stable).unwrap().as_str(),
            "https://github.com/obliqueco/elaris/releases/download/v0.1.0/Elaris-0.1.0-linux-aarch64.AppImage"
        );
        let wrong_arch = beta
            .as_str()
            .replace("aarch64.AppImage", "x86_64.AppImage")
            .parse()
            .unwrap();
        let alpha = beta
            .as_str()
            .replace("0.1.0-beta.3", "0.1.0-alpha.8")
            .parse()
            .unwrap();
        let foreign_host =
            Url::parse("https://example.com/Elaris-0.1.0-beta.3-linux-aarch64.AppImage").unwrap();
        assert!(transport.target_url(&wrong_arch).is_none());
        assert!(transport.target_url(&alpha).is_none());
        assert!(transport.target_url(&foreign_host).is_none());
        let short_digest = Url::parse("https://obliqueco.github.io/elaris/updates/linux/beta/aarch64/targets/0123abcd.Elaris-0.1.0-beta.3-linux-aarch64.AppImage").unwrap();
        assert!(transport.target_url(&short_digest).is_none());
    }

    #[test]
    fn github_release_redirects_are_limited_to_the_release_asset_cdn() {
        let accepted = "https://release-assets.githubusercontent.com/asset?token=opaque";
        assert!(Https::allowed_redirect(&Url::parse(accepted).unwrap()));
        for rejected in [
            "http://release-assets.githubusercontent.com/asset",
            "https://github.com/obliqueco/elaris/asset",
            "https://release-assets.githubusercontent.com.evil.test/asset",
            "https://user@release-assets.githubusercontent.com/asset",
        ] {
            assert!(!Https::allowed_redirect(&Url::parse(rejected).unwrap()));
        }
    }
    use std::{fs, path::PathBuf};

    #[test]
    fn transport_paths_stay_under_the_expected_origin_and_directory() {
        let base = Url::parse("https://updates.example/linux/metadata/").unwrap();
        for value in [
            "http://updates.example/linux/metadata/root.json",
            "https://example.org/linux/metadata/root.json",
            "https://updates.example/linux/metadata/../targets/fixture",
            "https://updates.example/linux/metadata/root.json?query=value",
            "https://name@updates.example/linux/metadata/root.json",
        ] {
            assert!(!Https::is_under(&Url::parse(value).unwrap(), &base));
        }
        assert!(Https::is_under(&base.join("2.root.json").unwrap(), &base));
    }

    #[test]
    #[ignore = "requires the signed repository from packaging/linux/tuf-fixture.py"]
    fn signed_repository_checks_targets_and_rejects_bad_metadata() {
        crate::linux::runtime().unwrap().block_on(async {
            let source = PathBuf::from(std::env::var_os("ELARIS_TUF_TEST_REPOSITORY").unwrap());
            let root = fs::read(source.join("trusted-root.json")).unwrap();
            let repo = tempfile::tempdir().unwrap();
            let state = tempfile::tempdir().unwrap();
            let metadata = repo.path().join("metadata");
            let targets = repo.path().join("targets");
            for path in [&metadata, &targets] {
                fs::create_dir(path).unwrap();
                for item in fs::read_dir(source.join(path.file_name().unwrap())).unwrap() {
                    let item = item.unwrap();
                    fs::copy(item.path(), path.join(item.file_name())).unwrap();
                }
            }
            let load = |root| {
                RepositoryLoader::new(
                    root,
                    Url::from_directory_path(&metadata).unwrap(),
                    Url::from_directory_path(&targets).unwrap(),
                )
                .datastore(state.path())
                .transport(tough::FilesystemTransport)
                .load()
            };
            let older = "0.1.0-alpha.5".parse().unwrap();
            let latest = "0.1.0-alpha.6".parse().unwrap();
            let verified = load(&root).await.unwrap();
            let arch = std::env::consts::ARCH;
            let other = if arch == "x86_64" {
                "aarch64"
            } else {
                "x86_64"
            };
            assert!(select(&verified, &older, Channel::Beta, arch).is_none());
            assert!(select(&verified, &older, Channel::Alpha, other).is_none());
            assert!(select(&verified, &latest, Channel::Alpha, arch).is_none());
            let (name, release) = select(&verified, &older, Channel::Alpha, arch).unwrap();
            let resolved_name = name.resolved();
            let target_path = fs::read_dir(&targets)
                .unwrap()
                .map(Result::unwrap)
                .map(|entry| entry.path())
                .find(|path| {
                    path.file_name().is_some_and(|file_name| {
                        file_name
                            .as_encoded_bytes()
                            .ends_with(resolved_name.as_bytes())
                    })
                })
                .expect("consistent-snapshot target file");
            let original = fs::read(&target_path).unwrap();
            let update = Update {
                repo: verified,
                name,
                release,
            };
            let cancelled = AtomicBool::new(false);
            let mut received = Vec::new();
            update
                .stream(&mut received, &cancelled, |_| {})
                .await
                .unwrap();
            assert_eq!(received, original);

            cancelled.store(true, Ordering::Release);
            assert!(
                update
                    .stream(&mut Vec::new(), &cancelled, |_| {})
                    .await
                    .is_err()
            );
            cancelled.store(false, Ordering::Release);
            for bytes in [
                fs::read(source.join("corrupt.AppImage")).unwrap(),
                original[..original.len() - 1].to_vec(),
                [original.as_slice(), b"extra"].concat(),
            ] {
                fs::write(&target_path, bytes).unwrap();
                assert!(
                    update
                        .stream(&mut Vec::new(), &cancelled, |_| {})
                        .await
                        .is_err()
                );
            }

            let timestamp = metadata.join("timestamp.json");
            for bad in ["expired-timestamp", "replayed-timestamp"] {
                fs::copy(source.join(bad).join("timestamp.json"), &timestamp).unwrap();
                assert!(load(&root).await.is_err(), "accepted {bad}");
            }
            let mut bad = fs::read(source.join("metadata/timestamp.json")).unwrap();
            let expires = bad.windows(7).position(|text| text == b"expires").unwrap();
            bad[expires] = b'X';
            fs::write(&timestamp, bad).unwrap();
            assert!(load(&root).await.is_err());
            fs::copy(source.join("metadata/timestamp.json"), &timestamp).unwrap();
            let unrelated = fs::read(source.join("unrelated-root.json")).unwrap();
            assert!(load(&unrelated).await.is_err());
        });
    }

    #[test]
    #[ignore = "requires the signed repository from packaging/linux/tuf-fixture.py"]
    fn unreachable_repository_is_a_check_failure_not_a_verification_failure() {
        crate::linux::runtime().unwrap().block_on(async {
            let source = PathBuf::from(std::env::var_os("ELARIS_TUF_TEST_REPOSITORY").unwrap());
            let root = fs::read(source.join("trusted-root.json")).unwrap();
            let datastore = tempfile::tempdir().unwrap();
            let installed = "0.1.0-alpha.5".parse().unwrap();
            let result = check(
                &root,
                "https://127.0.0.1:1/",
                datastore.path(),
                &installed,
                Channel::Alpha,
                std::env::consts::ARCH,
            )
            .await;
            assert!(matches!(result, Err(Failure::Check)));
        });
    }

    #[test]
    fn integrity_errors_carried_by_transport_failures_stay_verification_failures() {
        let integrity = TransportError::new_with_cause(
            TransportErrorKind::Other,
            "https://127.0.0.1:1/",
            tough::error::Error::MissingTransport,
        );
        let network = TransportError::new(TransportErrorKind::Other, "https://127.0.0.1:1/");
        assert!(matches!(
            transport_failure(&integrity),
            Failure::Verification
        ));
        assert!(matches!(transport_failure(&network), Failure::Check));
    }
}
