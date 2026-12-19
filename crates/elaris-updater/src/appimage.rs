// SPDX-License-Identifier: GPL-3.0-only

//! Read-only discovery of a type 2 AppImage installation.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct Candidate {
    pub path: PathBuf,
    pub device: u64,
    pub inode: u64,
}

/// Identify the running AppImage and capture its identity. A replacement operation
/// must independently check directory permissions, lock and revalidate the target.
pub fn discover() -> io::Result<Candidate> {
    let image = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .ok_or_else(unsupported)?;
    let mount = std::env::var_os("APPDIR")
        .map(PathBuf::from)
        .ok_or_else(unsupported)?;
    let executable = std::env::current_exe()?;
    if !mount.is_absolute()
        || !executable.starts_with(&mount)
        || executable.strip_prefix(&mount).ok() != Some(Path::new("usr/bin/elaris"))
        || !is_runtime_mount(
            &mount,
            image
                .file_name()
                .ok_or_else(unsupported)?
                .as_encoded_bytes(),
            &fs::read("/proc/self/mountinfo")?,
        )
    {
        return Err(unsupported());
    }
    // SAFETY: geteuid takes no arguments and has no pointer or lifetime requirements.
    let target = inspect(&image, unsafe { libc::geteuid() })?;
    if !mount_belongs_to_runtime(&mount, &target)? {
        return Err(unsupported());
    }
    Ok(target)
}

fn mount_belongs_to_runtime(mount: &Path, target: &Candidate) -> io::Result<bool> {
    // The type 2 runtime forks the FUSE server, preserves an open mount directory at
    // descriptor 1023, and execs AppRun in the parent. Together these tie the actual
    // mounted executable and the backing runtime inode to this process.
    let mount_handle = fs::metadata("/proc/self/fd/1023")?;
    let mount_path = fs::metadata(mount)?;
    if !mount_handle.is_dir()
        || mount_handle.dev() != mount_path.dev()
        || mount_handle.ino() != mount_path.ino()
    {
        return Ok(false);
    }
    runtime_process_uses_image(Path::new("/proc"), target)
}

fn runtime_process_uses_image(proc_root: &Path, target: &Candidate) -> io::Result<bool> {
    // The FUSE worker can daemonize and be reparented, so it is not necessarily a
    // direct child. Its executable still identifies the exact backing AppImage inode.
    for entry in fs::read_dir(proc_root)? {
        let entry = match entry {
            Ok(entry)
                if entry
                    .file_name()
                    .as_encoded_bytes()
                    .iter()
                    .all(u8::is_ascii_digit) =>
            {
                entry
            }
            _ => continue,
        };
        if fs::metadata(entry.path().join("exe")).is_ok_and(|executable| {
            executable.dev() == target.device && executable.ino() == target.inode
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn inspect(path: &Path, user: u32) -> io::Result<Candidate> {
    if !path.is_absolute() || path.canonicalize()? != path {
        return Err(unsupported());
    }
    let mut file = open_image(path)?;
    let metadata = file.metadata()?;
    let mode = metadata.mode();
    if !metadata.is_file()
        || metadata.uid() != user
        || metadata.nlink() != 1
        || mode & 0o100 == 0
        || mode & 0o7022 != 0
    {
        return Err(unsupported());
    }
    let mut header = [0; 20];
    file.read_exact(&mut header)?;
    if !type_two_for_host(&header) {
        return Err(unsupported());
    }
    Ok(Candidate {
        path: path.to_owned(),
        device: metadata.dev(),
        inode: metadata.ino(),
    })
}

fn open_image(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

pub(crate) fn type_two_for_host(header: &[u8; 20]) -> bool {
    let machine = u16::from_le_bytes([header[18], header[19]]);
    let host = match std::env::consts::ARCH {
        "x86_64" => 62,
        "aarch64" => 183,
        _ => return false,
    };
    header.starts_with(b"\x7fELF\x02\x01\x01") && &header[8..11] == b"AI\x02" && machine == host
}

fn is_runtime_mount(path: &Path, image_name: &[u8], mountinfo: &[u8]) -> bool {
    mountinfo.split(|byte| *byte == b'\n').any(|line| {
        let mut fields = line.split(|byte| *byte == b' ');
        let Some(mount) = fields.nth(4) else {
            return false;
        };
        let options = fields.next().unwrap_or_default();
        let kind = fields
            .find(|field| *field == b"-")
            .and_then(|_| fields.next());
        kind.is_some_and(|kind| is_appimage_fuse_subtype(kind, image_name))
            && options
                .split(|byte| *byte == b',')
                .any(|option| option == b"ro")
            && escaped_path_matches(mount, path.as_os_str().as_encoded_bytes())
    })
}

fn is_appimage_fuse_subtype(kind: &[u8], image_name: &[u8]) -> bool {
    matches!(kind, b"fuse" | b"fuse.AppImage" | b"fuse.squashfuse")
        || kind
            .strip_prefix(b"fuse.")
            .is_some_and(|subtype| !subtype.is_empty() && subtype == image_name)
}

fn escaped_path_matches(field: &[u8], path: &[u8]) -> bool {
    let mut input = field;
    for &byte in path {
        let Some((first, tail)) = input.split_first() else {
            return false;
        };
        if *first == b'\\' {
            let escaped: &[u8] = match byte {
                b' ' => b"040",
                b'\t' => b"011",
                b'\n' => b"012",
                b'\\' => b"134",
                _ => return false,
            };
            let Some(rest) = tail.strip_prefix(escaped) else {
                return false;
            };
            input = rest;
        } else if *first == byte {
            input = tail;
        } else {
            return false;
        }
    }
    input.is_empty()
}

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "unsupported AppImage installation",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_exact_read_only_appimage_mounts() {
        let name = b"Elaris-0.1.0-beta.4-linux-x86_64.AppImage";
        let subtype = [b"fuse.".as_slice(), name].concat();
        let mountinfo = [
            b"1 0 0:1 / /tmp/elaris\\040app ro,nosuid - ".as_slice(),
            &subtype,
            b" Elaris ro\n",
        ]
        .concat();
        assert!(is_runtime_mount(
            Path::new("/tmp/elaris app"),
            name,
            &mountinfo
        ));
        assert!(!is_runtime_mount(
            Path::new("/tmp/elaris"),
            name,
            &mountinfo
        ));

        let other_image =
            b"1 0 0:1 / /tmp/elaris\\040app ro,nosuid - fuse.Other.AppImage Elaris ro\n";
        assert!(!is_runtime_mount(
            Path::new("/tmp/elaris app"),
            name,
            other_image
        ));
        let writable = [
            b"1 0 0:1 / /tmp/elaris\\040app rw - ".as_slice(),
            &subtype,
            b" Elaris rw\n",
        ]
        .concat();
        assert!(!is_runtime_mount(
            Path::new("/tmp/elaris app"),
            name,
            &writable
        ));
        let generic = b"1 0 0:1 / /tmp/elaris\\040app ro - fuse.AppImage Elaris ro\n";
        assert!(is_runtime_mount(
            Path::new("/tmp/elaris app"),
            name,
            generic
        ));
    }

    #[test]
    fn associates_daemonized_fuse_worker_by_image_identity() {
        let proc_root = tempfile::tempdir().unwrap();
        let image = tempfile::NamedTempFile::new().unwrap();
        let target = image.as_file().metadata().unwrap();
        let process = proc_root.path().join("27182");
        fs::create_dir(&process).unwrap();
        std::os::unix::fs::symlink(image.path(), process.join("exe")).unwrap();
        let candidate = Candidate {
            path: image.path().to_owned(),
            device: target.dev(),
            inode: target.ino(),
        };

        assert!(runtime_process_uses_image(proc_root.path(), &candidate).unwrap());
        let unrelated = Candidate {
            device: target.dev(),
            inode: target.ino() + 1,
            ..candidate
        };
        assert!(!runtime_process_uses_image(proc_root.path(), &unrelated).unwrap());
    }

    #[test]
    fn rejects_wrong_image_format_and_architecture() {
        let mut header = [0; 20];
        header[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        header[8..11].copy_from_slice(b"AI\x02");
        let host: u16 = if cfg!(target_arch = "aarch64") {
            183
        } else {
            62
        };
        header[18..20].copy_from_slice(&host.to_le_bytes());
        assert_eq!(
            type_two_for_host(&header),
            cfg!(any(target_arch = "aarch64", target_arch = "x86_64"))
        );
        header[18..20].fill(0);
        assert!(!type_two_for_host(&header));
        header[18..20].copy_from_slice(&host.to_le_bytes());
        header[10] = 1;
        assert!(!type_two_for_host(&header));
    }
    #[test]
    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    fn inspects_user_executable_and_rejects_links_and_unsafe_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let directory = tempfile::tempdir().unwrap();
        let path = directory
            .path()
            .canonicalize()
            .unwrap()
            .join("Elaris.AppImage");
        let mut header = [0; 20];
        header[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        header[8..11].copy_from_slice(b"AI\x02");
        let host: u16 = if cfg!(target_arch = "aarch64") {
            183
        } else {
            62
        };
        header[18..20].copy_from_slice(&host.to_le_bytes());
        fs::write(&path, header).unwrap();
        let metadata = fs::metadata(&path).unwrap();
        let owner = metadata.uid();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(inspect(&path, owner).unwrap().inode, metadata.ino());
        assert!(inspect(&path, owner ^ 1).is_err());

        let link = path.with_extension("link");
        symlink(&path, &link).unwrap();
        assert!(inspect(&link, owner).is_err());
        let hardlink = path.with_extension("hardlink");
        fs::hard_link(&path, &hardlink).unwrap();
        assert!(inspect(&path, owner).is_err());
        fs::remove_file(hardlink).unwrap();

        fs::set_permissions(&path, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(inspect(&path, owner).is_err());
    }
}
