// SPDX-License-Identifier: GPL-3.0-only

use std::path::{Path, PathBuf};

use super::Source;

impl Source {
    /// The app bundle, Windows executable or desktop entry used for its icon.
    pub fn app(self) -> Option<PathBuf> {
        if cfg!(windows) {
            return super::windows::executable(self);
        }
        let home = PathBuf::from(std::env::var_os("HOME")?);
        if cfg!(target_os = "macos") {
            let names = self.browser().bundles;
            let roots = [PathBuf::from("/Applications"), home.join("Applications")];
            return roots.iter().find_map(|root| {
                names
                    .iter()
                    .map(|name| root.join(format!("{name}.app")))
                    .find(|path| path.is_dir())
            });
        }
        let entries = self.browser().desktop_entries;
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"));
        let mut dirs = vec![
            data.join("applications"),
            data.join("flatpak/exports/share/applications"),
        ];
        let system = std::env::var("XDG_DATA_DIRS")
            .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_owned());
        dirs.extend(
            system
                .split(':')
                .map(|dir| Path::new(dir).join("applications")),
        );
        dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
        dirs.iter().find_map(|dir| {
            entries
                .iter()
                .map(|entry| dir.join(format!("{entry}.desktop")))
                .find(|path| path.is_file())
        })
    }
}
