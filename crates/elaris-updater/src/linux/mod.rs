// SPDX-License-Identifier: GPL-3.0-only

//! Authenticated AppImage download and preparation on a background worker.

mod metadata;

use std::fs::{File, OpenOptions};
use std::future::Future;
use std::io::{self, Read, Seek};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use std::{ffi::CString, process::Command};

const METADATA_CHECK_TIMEOUT: Duration = Duration::from_secs(45);

async fn bounded_check<T>(
    timeout: Duration,
    future: impl Future<Output = Result<T, Failure>>,
) -> Result<T, Failure> {
    tokio::time::timeout(timeout, future)
        .await
        .map_err(|_| Failure::Check)?
}

use crate::{Channel, Failure, Release, Version, appimage};

/// Application-supplied trust anchors. Never construct this from profile or web content data.
#[derive(Clone, Copy)]
pub struct Trust<'a> {
    pub root: &'a [u8],
    pub repository: &'a str,
}

pub struct AvailableUpdate {
    update: metadata::Update,
    runtime: tokio::runtime::Runtime,
}

impl AvailableUpdate {
    pub fn release(&self) -> &Release {
        &self.update.release
    }

    /// Prepare an authenticated replacement. Call on a worker thread.
    ///
    /// The verified artifact is kept in a private, non-executable staging file until
    /// a shutdown coordinator can hand it to a replacement helper.
    pub fn prepare(
        self,
        installation: &Installation,
        cancelled: &AtomicBool,
        progress: impl FnMut(u64),
        verified: impl FnOnce(),
    ) -> Result<PreparedUpdate, Failure> {
        installation
            .revalidate()
            .map_err(|_| Failure::Installation)?;
        let (digest, expiration) = self.update.integrity()?;
        let directory = installation.directory.try_clone().map_err(staging_error)?;
        let anchor = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
        let stage = tempfile::Builder::new()
            .prefix(".elaris-update-")
            .tempdir_in(anchor)
            .map_err(staging_error)?;
        let mut artifact = OpenOptions::new()
            .read(true)
            .write(true)
            .mode(0o600)
            .create_new(true)
            .open(stage.path().join("AppImage"))
            .map_err(staging_error)?;
        self.runtime
            .block_on(self.update.stream(&mut artifact, cancelled, progress))?;
        verified();
        artifact.rewind().map_err(staging_error)?;
        let mut header = [0_u8; 20];
        artifact
            .read_exact(&mut header)
            .map_err(|_| Failure::Verification)?;
        if !appimage::type_two_for_host(&header) {
            return Err(Failure::Verification);
        }
        artifact.sync_all().map_err(staging_error)?;
        installation
            .revalidate()
            .map_err(|_| Failure::Installation)?;
        Ok(PreparedUpdate {
            artifact,
            stage,
            directory,
            digest,
            expiration,
            original_identity: (installation.candidate.device, installation.candidate.inode),
            release: self.update.release,
        })
    }
}

/// A verified artifact anchored by a file descriptor, with temporary storage scoped to this handle.
pub struct PreparedUpdate {
    artifact: File,
    stage: tempfile::TempDir,
    directory: File,
    digest: [u8; 32],
    expiration: i64,
    original_identity: (u64, u64),
    release: Release,
}

impl PreparedUpdate {
    pub fn release(&self) -> &Release {
        &self.release
    }

    pub fn size(&self) -> io::Result<u64> {
        Ok(self.artifact.metadata()?.len())
    }

    /// Rebind the staged artifact to a newly fetched, currently valid TUF generation.
    /// The caller obtains `update` through `check`, which verifies the configured root,
    /// metadata signatures, versions, expiration, channel, and architecture.
    pub fn refresh_metadata(&mut self, update: AvailableUpdate) -> Result<(), Failure> {
        let (digest, expiration) = update.update.integrity()?;
        let now = unix_seconds().ok_or(Failure::Check)?;
        if !authenticated_target_matches(
            &self.release,
            &self.digest,
            update.release(),
            &digest,
            expiration,
            now,
        ) {
            return Err(Failure::Verification);
        }
        self.expiration = expiration;
        Ok(())
    }

    pub fn metadata_expired(&self) -> bool {
        unix_seconds().is_none_or(|now| !metadata_is_fresh(self.expiration, now))
    }
}

fn unix_seconds() -> Option<u64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
}

fn metadata_is_fresh(expiration: i64, now: u64) -> bool {
    u64::try_from(expiration).is_ok_and(|expiration| now < expiration)
}

fn authenticated_target_matches(
    staged: &Release,
    staged_digest: &[u8; 32],
    current: &Release,
    current_digest: &[u8; 32],
    expiration: i64,
    now: u64,
) -> bool {
    metadata_is_fresh(expiration, now)
        && staged.version == current.version
        && staged.channel == current.channel
        && staged.size == current.size
        && staged_digest == current_digest
}

pub struct Installation {
    candidate: appimage::Candidate,
    directory: File,
    executable: File,
}

impl Installation {
    pub fn discover() -> io::Result<Self> {
        if !cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "unsupported AppImage architecture",
            ));
        }
        let candidate = appimage::discover()?;
        let parent = candidate.path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(parent)?;
        let executable = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&candidate.path)?;
        let result = Self {
            candidate,
            directory,
            executable,
        };
        result.revalidate()?;
        lock_file(&result.executable, libc::LOCK_SH)?;
        Ok(result)
    }

    fn revalidate(&self) -> io::Result<()> {
        // SAFETY: geteuid has no arguments or memory requirements.
        let owner = unsafe { libc::geteuid() };
        let directory = self.directory.metadata()?;
        let parent = self
            .candidate
            .path
            .parent()
            .ok_or(io::ErrorKind::InvalidInput)?;
        let current_parent = std::fs::symlink_metadata(parent)?;
        if !current_parent.is_dir()
            || current_parent.dev() != directory.dev()
            || current_parent.ino() != directory.ino()
            || directory.uid() != owner
            || directory.mode() & 0o7022 != 0
            || directory.mode() & 0o300 != 0o300
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "unsafe AppImage directory",
            ));
        }
        let executable = self.executable.metadata()?;
        let current = appimage::inspect(&self.candidate.path, owner)?;
        if current.device != self.candidate.device
            || current.inode != self.candidate.inode
            || current.device != directory.dev()
            || current.device != executable.dev()
            || current.inode != executable.ino()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "AppImage identity changed",
            ));
        }
        Ok(())
    }

    /// Relaunch the unchanged installation after a failed post-shutdown update check.
    pub fn relaunch(self) -> io::Error {
        if let Err(error) = self.revalidate() {
            return error;
        }
        relaunch_path(self.candidate.path)
    }
}

/// Replace the installed file after the browser has finished its shutdown hooks.
/// A cooperating instance holding the old image prevents the exclusive lock.
/// This primitive does not initiate shutdown or launch a process.
pub fn replace_after_shutdown(
    installation: &Installation,
    prepared: PreparedUpdate,
) -> Result<InstalledUpdate, Failure> {
    let path = installation.candidate.path.clone();
    let durability_warning = exchange(installation, prepared).map_err(staging_error)?;
    Ok(InstalledUpdate {
        path,
        durability_warning,
    })
}

#[cfg(test)]
fn replace_after_shutdown_with_sync(
    installation: &Installation,
    prepared: PreparedUpdate,
    sync_directories: impl FnOnce(&File, &File) -> io::Result<()>,
) -> Result<InstalledUpdate, Failure> {
    let result = installation.candidate.path.clone();
    let durability_warning = exchange_with(installation, prepared, unix_seconds, sync_directories)
        .map_err(staging_error)?;
    Ok(InstalledUpdate {
        path: result,
        durability_warning,
    })
}

fn exchange(installation: &Installation, prepared: PreparedUpdate) -> io::Result<bool> {
    exchange_with(installation, prepared, unix_seconds, |directory, stage| {
        directory.sync_all().and_then(|()| stage.sync_all())
    })
}

fn exchange_with(
    installation: &Installation,
    prepared: PreparedUpdate,
    mut now: impl FnMut() -> Option<u64>,
    sync_directories: impl FnOnce(&File, &File) -> io::Result<()>,
) -> io::Result<bool> {
    let now_seconds = now().ok_or_else(|| io::Error::other("system clock is before Unix epoch"))?;
    if !metadata_is_fresh(prepared.expiration, now_seconds) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "update metadata expired",
        ));
    }
    lock_file(&installation.executable, libc::LOCK_EX)?;
    installation.revalidate()?;
    let directory = prepared.directory.metadata()?;
    let parent = installation.directory.metadata()?;
    if prepared.original_identity != (installation.candidate.device, installation.candidate.inode)
        || (directory.dev(), directory.ino()) != (parent.dev(), parent.ino())
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let stage = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(prepared.stage.path())?;
    let verified = prepared.artifact.metadata()?;
    let current = std::fs::symlink_metadata(prepared.stage.path().join("AppImage"))?;
    if !current.is_file()
        || current.uid() != directory.uid()
        || current.mode() & 0o7777 != 0o600
        || current.nlink() != 1
        || (current.dev(), current.ino()) != (verified.dev(), verified.ino())
        || Some(current.len()) != prepared.release.size
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut artifact = &prepared.artifact;
    artifact.rewind()?;
    let mut hasher = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = artifact.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    if hasher.finish().as_ref() != prepared.digest {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "staged AppImage changed",
        ));
    }
    let old_permissions = installation.executable.metadata()?.mode() & 0o755;
    prepared
        .artifact
        .set_permissions(std::fs::Permissions::from_mode(old_permissions))?;
    prepared.artifact.sync_all()?;
    stage.sync_all()?;
    let name = installation
        .candidate
        .path
        .file_name()
        .ok_or(io::ErrorKind::InvalidInput)?;
    let name = CString::new(name.as_encoded_bytes()).map_err(|_| io::ErrorKind::InvalidInput)?;
    installation.revalidate()?;
    let now_seconds = now().ok_or_else(|| io::Error::other("system clock is before Unix epoch"))?;
    if !metadata_is_fresh(prepared.expiration, now_seconds) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "update metadata expired before replacement",
        ));
    }
    // SAFETY: both names are NUL terminated, both open descriptors are directories,
    // and exchanging the entries atomically preserves the original in the staging directory.
    let status = unsafe {
        libc::renameat2(
            stage.as_raw_fd(),
            c"AppImage".as_ptr(),
            installation.directory.as_raw_fd(),
            name.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    if sync_directories(&installation.directory, &stage).is_err() {
        // Retain the original bytes if the filesystem could not confirm durability.
        let _ = prepared.stage.keep();
        return Ok(true);
    }
    Ok(false)
}

pub struct InstalledUpdate {
    path: PathBuf,
    durability_warning: bool,
}

impl InstalledUpdate {
    pub fn durability_warning(&self) -> bool {
        self.durability_warning
    }

    /// Relaunch without replaying arguments or carrying over the previous AppImage mount.
    pub fn relaunch(self) -> io::Error {
        relaunch_path(self.path)
    }
}

fn relaunch_path(path: PathBuf) -> io::Error {
    use std::os::unix::process::CommandExt;
    Command::new(path)
        .env_remove("APPIMAGE")
        .env_remove("APPDIR")
        .env_remove("ARGV0")
        .env_remove("OWD")
        .env_remove("APPIMAGE_EXTRACT_AND_RUN")
        .env_remove("TARGET_APPIMAGE")
        .env_remove("ELARIS_LINUX_TUF_ROOT")
        .env_remove("ELARIS_LINUX_TUF_REPOSITORY")
        .env_remove("ELARIS_LINUX_FIXTURE_VERSION")
        .env_remove("ELARIS_LADYBIRD_RESOURCE_DIR")
        .exec()
}

/// Fetch authenticated metadata. The datastore must be private and unique to this
/// repository, release channel and architecture. Call on a worker thread.
pub fn check(
    trust: Trust<'_>,
    datastore: &Path,
    installed: &Version,
    channel: Channel,
) -> Result<Option<AvailableUpdate>, Failure> {
    let _lock = metadata_lock(datastore).map_err(|_| Failure::Check)?;
    let runtime = runtime()?;
    let update = runtime.block_on(bounded_check(
        METADATA_CHECK_TIMEOUT,
        metadata::check(
            trust.root,
            trust.repository,
            datastore,
            installed,
            channel,
            std::env::consts::ARCH,
        ),
    ))?;
    Ok(update.map(|update| AvailableUpdate { update, runtime }))
}

fn runtime() -> Result<tokio::runtime::Runtime, Failure> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Failure::Check)
}

fn metadata_lock(dir: &Path) -> io::Result<File> {
    use std::os::unix::fs::DirBuilderExt;

    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let metadata = std::fs::symlink_metadata(dir)?;
    // SAFETY: geteuid has no arguments or memory requirements.
    if !metadata.is_dir()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join(".elaris-lock"))?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.nlink() != 1 || metadata.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    lock_file(&file, libc::LOCK_EX)?;
    Ok(file)
}

fn staging_error(error: io::Error) -> Failure {
    match error.kind() {
        io::ErrorKind::StorageFull => Failure::DiskFull,
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Failure::ReadOnly,
        _ => Failure::Installation,
    }
}

fn lock_file(file: &File, mode: libc::c_int) -> io::Result<()> {
    // SAFETY: the descriptor stays open for the duration of this nonblocking lock request.
    if unsafe { libc::flock(file.as_raw_fd(), mode | libc::LOCK_NB) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installation(directory: &Path) -> Installation {
        let path = directory.join("Elaris.AppImage");
        let mut image = [0_u8; 20];
        image[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        image[8..11].copy_from_slice(b"AI\x02");
        let machine: u16 = if cfg!(target_arch = "aarch64") {
            183
        } else {
            62
        };
        image[18..20].copy_from_slice(&machine.to_le_bytes());
        std::fs::write(&path, image).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let executable = File::open(&path).unwrap();
        let metadata = executable.metadata().unwrap();
        lock_file(&executable, libc::LOCK_SH).unwrap();
        Installation {
            candidate: appimage::Candidate {
                device: metadata.dev(),
                inode: metadata.ino(),
                path,
            },
            directory: File::open(directory).unwrap(),
            executable,
        }
    }

    fn prepared(installation: &Installation, bytes: &[u8]) -> PreparedUpdate {
        let directory = installation.directory.try_clone().unwrap();
        let anchor = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
        let stage = tempfile::tempdir_in(anchor).unwrap();
        let artifact = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .mode(0o600)
            .open(stage.path().join("AppImage"))
            .unwrap();
        std::io::Write::write_all(&mut &artifact, bytes).unwrap();
        PreparedUpdate {
            artifact,
            stage,
            directory,
            digest: aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, bytes)
                .as_ref()
                .try_into()
                .unwrap(),
            expiration: i64::MAX,
            original_identity: (installation.candidate.device, installation.candidate.inode),
            release: Release {
                version: "0.1.0-alpha.6".parse().unwrap(),
                channel: Channel::Alpha,
                notes: String::new(),
                size: Some(bytes.len() as u64),
            },
        }
    }

    #[test]
    fn fresh_metadata_must_authenticate_the_same_latest_staged_target() {
        let staged = Release {
            version: "0.1.0-beta.3".parse().unwrap(),
            channel: Channel::Beta,
            notes: String::new(),
            size: Some(64),
        };
        let digest = [7; 32];
        assert!(authenticated_target_matches(
            &staged, &digest, &staged, &digest, 200, 100,
        ));
        assert!(!metadata_is_fresh(100, 100));
        assert!(!metadata_is_fresh(-1, 0));

        let changed_digest = [8; 32];
        assert!(!authenticated_target_matches(
            &staged,
            &digest,
            &staged,
            &changed_digest,
            200,
            100,
        ));
        let newer = Release {
            version: "0.1.0-beta.4".parse().unwrap(),
            ..staged.clone()
        };
        assert!(!authenticated_target_matches(
            &staged, &digest, &newer, &digest, 200, 100,
        ));
        assert!(!authenticated_target_matches(
            &staged, &digest, &staged, &digest, 100, 100,
        ));
    }

    #[test]
    fn metadata_revalidation_has_a_bounded_deadline() {
        let runtime = runtime().unwrap();
        let result = runtime.block_on(bounded_check(Duration::from_millis(1), async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            Ok::<(), Failure>(())
        }));
        assert!(matches!(result, Err(Failure::Check)));
    }

    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn expired_metadata_rejects_replacement_and_preserves_original() {
        let temp = tempfile::tempdir().unwrap();
        let installed = installation(temp.path());
        let original = std::fs::read(&installed.candidate.path).unwrap();
        let path = installed.candidate.path.clone();
        let mut replacement = prepared(&installed, b"verified fixture");
        replacement.expiration = 0;

        assert!(exchange(&installed, replacement).is_err());
        assert_eq!(std::fs::read(path).unwrap(), original);
    }

    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn metadata_expiring_during_hashing_rejects_exchange() {
        let temp = tempfile::tempdir().unwrap();
        let installed = installation(temp.path());
        let original = std::fs::read(&installed.candidate.path).unwrap();
        let path = installed.candidate.path.clone();
        let mut replacement = prepared(&installed, b"verified fixture");
        let expiry = unix_seconds().unwrap() + 2;
        replacement.expiration = i64::try_from(expiry).unwrap();
        let calls = std::cell::Cell::new(0);

        let result = exchange_with(
            &installed,
            replacement,
            || {
                if calls.replace(calls.get() + 1) == 0 {
                    Some(expiry - 1)
                } else {
                    Some(expiry)
                }
            },
            |directory, stage| directory.sync_all().and_then(|()| stage.sync_all()),
        );
        assert!(result.is_err());
        assert_eq!(std::fs::read(path).unwrap(), original);
    }

    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn atomic_replacement_preserves_filename_and_permissions() {
        let temp = tempfile::tempdir().unwrap();
        let installed = installation(temp.path());
        let replacement = prepared(&installed, b"verified fixture");
        let final_path = installed.candidate.path.clone();
        replace_after_shutdown(&installed, replacement).expect("atomic replacement");
        assert_eq!(std::fs::read(&final_path).unwrap(), b"verified fixture");
        assert_eq!(
            std::fs::metadata(&final_path).unwrap().mode() & 0o7777,
            0o700
        );
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
    }

    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn post_exchange_sync_failure_relaunches_verified_replacement_and_keeps_recovery_copy() {
        let temp = tempfile::tempdir().unwrap();
        let installed = installation(temp.path());
        let original = std::fs::read(&installed.candidate.path).unwrap();
        let final_path = installed.candidate.path.clone();
        let replacement = prepared(&installed, b"verified fixture");

        let result = replace_after_shutdown_with_sync(&installed, replacement, |_, _| {
            Err(io::Error::other("injected directory sync failure"))
        })
        .unwrap();

        assert!(result.durability_warning());
        assert_eq!(std::fs::read(&final_path).unwrap(), b"verified fixture");
        let recovery = std::fs::read_dir(temp.path())
            .unwrap()
            .map(Result::unwrap)
            .find(|entry| entry.path().is_dir())
            .expect("old image recovery directory");
        assert_eq!(
            std::fs::read(recovery.path().join("AppImage")).unwrap(),
            original
        );
    }

    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn changed_staged_bytes_and_concurrent_instance_preserve_original() {
        let temp = tempfile::tempdir().unwrap();
        let installed = installation(temp.path());
        let original = std::fs::read(&installed.candidate.path).unwrap();
        let path = installed.candidate.path.clone();
        let replacement = prepared(&installed, b"verified fixture");
        std::fs::write(
            replacement.stage.path().join("AppImage"),
            b"tampered fixture",
        )
        .unwrap();
        assert!(exchange(&installed, replacement).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);

        let replacement = prepared(&installed, b"verified fixture");
        lock_file(&installed.executable, libc::LOCK_SH).unwrap();
        let concurrent = File::open(&path).unwrap();
        lock_file(&concurrent, libc::LOCK_SH).unwrap();
        assert!(exchange(&installed, replacement).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}
