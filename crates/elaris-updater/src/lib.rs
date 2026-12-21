// SPDX-License-Identifier: GPL-3.0-only

//! Application-wide update state and release policy, independent of browser windows.

pub use semver::Version;

#[cfg(target_os = "linux")]
pub mod appimage;

#[cfg(all(target_os = "linux", feature = "linux-updates"))]
pub mod linux;

#[cfg(all(target_os = "macos", feature = "sparkle"))]
pub mod sparkle;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    Alpha,
    Beta,
    Stable,
}

impl Channel {
    pub fn classify(version: &Version) -> Option<Self> {
        let pre = version.pre.as_str();
        if pre.is_empty() {
            return Some(if version.major == 0 {
                Self::Beta
            } else {
                Self::Stable
            });
        }
        let (name, ordinal) = pre.split_once('.')?;
        if ordinal.is_empty()
            || ordinal.starts_with('0')
            || !ordinal.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        match name {
            "alpha" => Some(Self::Alpha),
            "beta" => Some(Self::Beta),
            _ => None,
        }
    }

    pub fn matches(self, version: &Version) -> bool {
        matches!(
            (self, Self::classify(version)),
            (Self::Alpha, Some(Self::Alpha))
                | (Self::Beta, Some(Self::Beta | Self::Stable))
                | (Self::Stable, Some(Self::Stable))
        )
    }

    pub fn accepts(self, release_channel: Self, version: &Version) -> bool {
        Self::classify(version) == Some(release_channel) && self.matches(version)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Release {
    pub version: Version,
    pub channel: Channel,
    pub notes: String,
    pub size: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Check,
    Download,
    Verification,
    Installation,
    ReadOnly,
    DiskFull,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum State {
    Unsupported,
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading { release: Release, bytes: u64 },
    Verifying(Release),
    Preparing(Release),
    Ready(Release),
    Installing,
    Failed(Failure),
}

/// The application executes backend operations outside the rendering path and
/// supplies the operation token when delivering completion events.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Operation(u64);

pub struct Service {
    installed: Version,
    channel: Channel,
    state: State,
    generation: u64,
    restart_requested: bool,
    installed_candidate: Option<Release>,
}

impl Service {
    pub fn new(installed: Version, channel: Channel, supported: bool) -> Self {
        Self {
            installed,
            channel,
            state: if supported {
                State::Idle
            } else {
                State::Unsupported
            },
            generation: 0,
            restart_requested: false,
            installed_candidate: None,
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn check(&mut self) -> Option<Operation> {
        if !matches!(self.state, State::Idle | State::UpToDate | State::Failed(_)) {
            return None;
        }
        Some(self.begin(State::Checking))
    }

    pub fn checked(&mut self, operation: Operation, result: Result<Option<Release>, Failure>) {
        if !self.current(operation) || self.state != State::Checking {
            return;
        }
        self.state = match result {
            Ok(Some(release))
                if self.channel.accepts(release.channel, &release.version)
                    && release.version.cmp_precedence(&self.installed).is_gt() =>
            {
                State::Available(release)
            }
            Ok(_) => State::UpToDate,
            Err(error) => State::Failed(error),
        };
    }

    pub fn download(&mut self, restart_requested: bool) -> Option<Operation> {
        let State::Available(release) = &self.state else {
            return None;
        };
        self.restart_requested = restart_requested;
        Some(self.begin(State::Downloading {
            release: release.clone(),
            bytes: 0,
        }))
    }

    pub fn progress(&mut self, operation: Operation, bytes: u64) {
        if self.current(operation)
            && let State::Downloading {
                bytes: previous,
                release,
            } = &mut self.state
            && bytes >= *previous
            && release.size.is_none_or(|size| bytes <= size)
        {
            *previous = bytes;
        }
    }

    pub fn cancel_download(&mut self) -> bool {
        let State::Downloading { release, .. } = &self.state else {
            return false;
        };
        self.restart_requested = false;
        self.begin(State::Available(release.clone()));
        true
    }

    pub fn download_failed(&mut self, operation: Operation, error: Failure) {
        if self.current(operation) && matches!(self.state, State::Downloading { .. }) {
            self.restart_requested = false;
            self.state = State::Failed(error);
        }
    }

    pub fn downloaded(&mut self, operation: Operation) {
        if self.current(operation)
            && let State::Downloading { release, .. } = &self.state
        {
            self.state = State::Verifying(release.clone());
        }
    }

    pub fn verified(&mut self, operation: Operation, result: Result<(), Failure>) {
        if self.current(operation)
            && let State::Verifying(release) = &self.state
        {
            self.state = match result {
                Ok(()) => State::Preparing(release.clone()),
                Err(error) => {
                    self.restart_requested = false;
                    State::Failed(error)
                }
            };
        }
    }

    pub fn prepared(&mut self, operation: Operation, result: Result<(), Failure>) {
        if self.current(operation)
            && let State::Preparing(release) = &self.state
        {
            self.state = match result {
                Ok(()) => State::Ready(release.clone()),
                Err(error) => {
                    self.restart_requested = false;
                    State::Failed(error)
                }
            };
        }
    }

    /// Revalidates a staged update before installation without dropping restart consent.
    pub fn refresh_prepared(&mut self) -> Option<Operation> {
        let State::Ready(release) = &self.state else {
            return None;
        };
        Some(self.begin(State::Preparing(release.clone())))
    }

    pub fn restart_requested(&self) -> bool {
        self.restart_requested && matches!(self.state, State::Ready(_))
    }

    /// Called by the application after it accepts the request to shut down.
    pub fn install(&mut self) -> Option<Operation> {
        let State::Ready(release) = &self.state else {
            return None;
        };
        self.installed_candidate = Some(release.clone());
        self.restart_requested = false;
        Some(self.begin(State::Installing))
    }

    pub fn installed(&mut self, operation: Operation, result: Result<(), Failure>) {
        if !self.current(operation) || self.state != State::Installing {
            return;
        }
        let candidate = self.installed_candidate.take();
        self.state = match result {
            Ok(()) => {
                if let Some(release) = candidate {
                    self.installed = release.version;
                }
                State::UpToDate
            }
            Err(error) => State::Failed(error),
        };
    }

    fn begin(&mut self, state: State) -> Operation {
        self.generation += 1;
        self.state = state;
        Operation(self.generation)
    }

    fn current(&self, operation: Operation) -> bool {
        operation.0 == self.generation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(value: &str) -> Version {
        Version::parse(value).unwrap()
    }

    fn release(value: &str, channel: Channel) -> Release {
        Release {
            version: version(value),
            channel,
            notes: String::new(),
            size: Some(100),
        }
    }

    #[test]
    fn semantic_ordering() {
        let ordered = [
            "0.1.0-alpha.4",
            "0.1.0-alpha.10",
            "0.1.0-beta.1",
            "0.1.0",
            "0.2.0",
        ];
        assert!(
            ordered
                .windows(2)
                .all(|pair| version(pair[0]) < version(pair[1]))
        );
    }

    #[test]
    fn rejects_downgrades_and_channel_substitution() {
        let mut service = Service::new(version("0.1.0-beta.2"), Channel::Beta, true);
        for candidate in [
            release("0.1.0-beta.1", Channel::Beta),
            release("0.1.0", Channel::Stable),
        ] {
            let check = service.check().unwrap();
            service.checked(check, Ok(Some(candidate)));
            assert_eq!(service.state(), &State::UpToDate);
        }
    }

    #[test]
    fn beta_installations_can_advance_to_stable_without_admitting_alpha() {
        let stable = version("1.0.0");
        let beta = version("0.1.0-beta.3");
        assert!(Channel::Beta.accepts(Channel::Stable, &stable));
        assert!(!Channel::Stable.accepts(Channel::Beta, &beta));
        assert!(!Channel::Beta.accepts(Channel::Alpha, &version("0.1.0-alpha.9")));

        let mut service = Service::new(version("0.1.0-beta.2"), Channel::Beta, true);
        let check = service.check().unwrap();
        service.checked(check, Ok(Some(release("1.0.0", Channel::Stable))));
        assert!(matches!(service.state(), State::Available(_)));
    }

    #[test]
    fn serializes_operations_and_ignores_stale_callbacks() {
        let mut service = Service::new(version("1.0.0"), Channel::Stable, true);
        let check = service.check().unwrap();
        assert!(service.check().is_none());
        service.checked(check, Ok(Some(release("1.1.0", Channel::Stable))));
        let cancelled = service.download(false).unwrap();
        assert!(service.download(false).is_none());
        assert!(service.cancel_download());
        let download = service.download(false).unwrap();
        service.downloaded(cancelled);
        service.verified(download, Ok(()));
        assert!(matches!(service.state(), State::Downloading { .. }));
        service.downloaded(download);
        service.verified(download, Err(Failure::Verification));
        assert_eq!(service.state(), &State::Failed(Failure::Verification));
        assert!(service.check().is_some());
    }
    #[test]
    fn background_download_waits_and_manual_download_requests_restart_after_preparation() {
        for consent in [false, true] {
            let mut service = Service::new(version("1.0.0"), Channel::Stable, true);
            let check = service.check().unwrap();
            let candidate = release("1.1.0", Channel::Stable);
            service.checked(check, Ok(Some(candidate.clone())));

            let download = service.download(consent).unwrap();
            assert!(service.install().is_none());
            assert!(!service.restart_requested());
            service.downloaded(download);
            assert!(service.install().is_none());
            service.verified(download, Ok(()));
            assert!(matches!(service.state(), State::Preparing(_)));
            assert!(!service.restart_requested());
            assert!(service.install().is_none());
            service.prepared(download, Ok(()));
            assert_eq!(service.restart_requested(), consent);

            let install = service.install().unwrap();
            assert!(service.install().is_none());
            assert!(!service.restart_requested());
            service.installed(download, Ok(()));
            assert_eq!(service.state(), &State::Installing);
            service.installed(install, Ok(()));
            assert_eq!(service.state(), &State::UpToDate);
            let check = service.check().unwrap();
            service.checked(check, Ok(Some(candidate)));
            assert_eq!(service.state(), &State::UpToDate);
        }
    }

    #[test]
    fn refreshing_staged_metadata_preserves_consent_until_the_refresh_result() {
        let mut service = Service::new(version("1.0.0"), Channel::Stable, true);
        let check = service.check().unwrap();
        service.checked(check, Ok(Some(release("1.1.0", Channel::Stable))));
        let download = service.download(true).unwrap();
        service.downloaded(download);
        service.verified(download, Ok(()));
        service.prepared(download, Ok(()));
        assert!(service.restart_requested());

        let refresh = service.refresh_prepared().unwrap();
        assert!(matches!(service.state(), State::Preparing(_)));
        assert!(!service.restart_requested());
        service.prepared(refresh, Ok(()));
        assert!(service.restart_requested());

        let refresh = service.refresh_prepared().unwrap();
        service.prepared(refresh, Err(Failure::Verification));
        assert_eq!(service.state(), &State::Failed(Failure::Verification));
        assert!(!service.restart_requested());
    }

    #[test]
    fn failed_download_clears_restart_consent_and_allows_retry() {
        let mut service = Service::new(version("1.0.0"), Channel::Stable, true);
        let check = service.check().unwrap();
        let candidate = release("1.1.0", Channel::Stable);
        service.checked(check, Ok(Some(candidate.clone())));
        let download = service.download(true).unwrap();
        service.download_failed(download, Failure::Download);
        assert_eq!(service.state(), &State::Failed(Failure::Download));
        let retry = service.check().unwrap();
        service.checked(retry, Ok(Some(candidate)));
        let download = service.download(false).unwrap();
        service.downloaded(download);
        service.verified(download, Ok(()));
        service.prepared(download, Ok(()));
        assert!(!service.restart_requested());
    }

    #[test]
    fn release_channel_classification_rejects_unknown_or_malformed_prereleases() {
        assert_eq!(
            Channel::classify(&"0.1.0-alpha.5".parse().unwrap()),
            Some(Channel::Alpha)
        );
        assert_eq!(
            Channel::classify(&"0.1.0-beta.1".parse().unwrap()),
            Some(Channel::Beta)
        );
        assert_eq!(
            Channel::classify(&"0.1.0".parse().unwrap()),
            Some(Channel::Beta)
        );
        assert!(!Channel::Stable.accepts(Channel::Beta, &version("0.1.0")));
        assert_eq!(
            Channel::classify(&"1.0.0".parse().unwrap()),
            Some(Channel::Stable)
        );
        assert_eq!(Channel::classify(&"0.1.0-rc.1".parse().unwrap()), None);
        assert_eq!(Channel::classify(&"0.1.0-alpha".parse().unwrap()), None);
        assert_eq!(Channel::classify(&"0.1.0-beta.0".parse().unwrap()), None);
    }
}
