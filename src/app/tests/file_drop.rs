// SPDX-License-Identifier: GPL-3.0-only

//! Files dragged in from another app over a web page.

use super::page_undo::window;
use crate::engine::{Command, FakeEngine, ViewCommand};
use elaris::engine_api::FileDragStage;
use std::path::PathBuf;

/// The file drag stages the page received, with the paths each carried.
fn stages(fake: &FakeEngine) -> Vec<(FileDragStage, Vec<PathBuf>)> {
    fake.commands
        .try_iter()
        .filter_map(|command| match command {
            Command::View(_, ViewCommand::FileDrag { stage, paths, .. }) => Some((stage, paths)),
            _ => None,
        })
        .collect()
}

#[test]
fn files_dropped_on_the_page_reach_it_as_a_drag() {
    let (mut runtime, fake) = window();
    let paths = vec![PathBuf::from("/tmp/a.png"), PathBuf::from("/tmp/b.txt")];
    let at = Some((640.0, 400.0));

    runtime.drag_files(paths.clone(), at);
    runtime.frame(0.1);
    runtime.drop_files(paths.clone(), at);
    runtime.frame(0.2);

    // Rune ends the hover before it runs the drop, so the page hears the drag leave first. The
    // bridge starts the drag again for the drop, which Ladybird needs.
    assert_eq!(
        stages(&fake),
        [
            (FileDragStage::Start, paths.clone()),
            (FileDragStage::Move, Vec::new()),
            (FileDragStage::End, Vec::new()),
            (FileDragStage::Drop, paths),
        ]
    );
}

#[test]
fn a_drag_that_leaves_the_page_ends_without_a_drop() {
    let (mut runtime, fake) = window();
    let paths = vec![PathBuf::from("/tmp/a.png")];

    runtime.drag_files(paths.clone(), Some((640.0, 400.0)));
    runtime.frame(0.1);
    runtime.drag_files_leave();
    runtime.frame(0.2);

    let stages = stages(&fake);
    assert_eq!(stages.first().map(|s| s.0), Some(FileDragStage::Start));
    assert_eq!(stages.last().map(|s| s.0), Some(FileDragStage::End));
    assert!(stages.iter().all(|s| s.0 != FileDragStage::Drop));
}
