// SPDX-License-Identifier: GPL-3.0-only

//! Owner-thread contract. Commands describe browser intent, updates report observed
//! state. The renderer publishes directly into the target supplied with each view.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use super::{Command, Update, drain_for_runtime};

pub(super) trait Backend: Sized {
    /// The only backend handle used across threads. Replaced on restart.
    type Waker: Send + 'static;
    fn wake(waker: &Self::Waker);

    /// The optional warning reports a rejected download directory.
    fn start(
        profile: PathBuf,
        download_directory: Option<PathBuf>,
    ) -> Result<(Self, Option<String>), String>;
    fn waker(&mut self) -> Result<Self::Waker, String>;
    fn apply(&mut self, command: Command) -> Option<Update>;
    /// Wait for work, returning immediately for already pending events.
    fn wait(&mut self) -> Result<(), String>;
    fn handle_events(&mut self) -> Vec<Update>;
    #[cfg(target_os = "macos")]
    fn public_download_progress(&self) -> elaris_core::downloads::PublicProgress;
    /// Release views before their application and session.
    fn close(self);
}

/// Shutdown and channel disconnect both stop the loop before another blocking wait.
pub(super) fn dispatch(
    runtime: &mut impl Backend,
    commands: &Receiver<Command>,
    generation: u64,
    report: &impl Fn(Update),
) -> bool {
    drain_for_runtime(commands, generation, |command| {
        if let Some(update) = runtime.apply(command) {
            report(update);
        }
    })
}
