// SPDX-License-Identifier: GPL-3.0-only

//! Tab drag for the sidebar: the shared drag state, its gestures, drop geometry, edge scrolling and the settle
//! animation.

mod geometry;
mod gesture;
mod outline;
mod scroll;
mod settle;
mod state;
mod target;
mod types;
mod view;

pub(crate) use geometry::{
    favourite_columns, favourite_row_ranges, favourite_tile_width, pinned_tiles,
};
pub(crate) use state::TabDragState;
pub(crate) use types::{DragVisual, MoveResult, PreviewItem, PreviewRow, RowKind, TabDropTarget};

// Rune suppresses a click once travel exceeds four points on either axis.
const DRAG_THRESHOLD: f32 = 4.0;
const TARGET_HYSTERESIS: f32 = 4.0;
