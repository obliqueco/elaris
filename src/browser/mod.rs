// SPDX-License-Identifier: GPL-3.0-only

//! The browser: its tabs, which one is active, and the one engine behind them all.
//!
//! ```ignore
//! let tab = browser.open_tab("https://example.com")?;
//! browser.activate_tab(tab);
//! browser.navigate(tab, "https://ladybird.org")?;
//! browser.reload(tab);
//! browser.close_tab(tab);
//! ```
//!
//! Every operation returns at once. What it asks of the engine happens on the engine's thread,
//! and its outcome (the committed address, title, loading state, errors) arrives in the tab's
//! state through [`Browser::poll_noticed`]. Tabs are named by [`TabId`]s, which are never reused: an
//! operation on a tab that has closed does nothing, and nothing the engine reports about a closed
//! tab reaches another one. Visible tabs each have a viewport. The active tab receives keyboard
//! input, and hidden tabs keep their pages but stop painting.

mod accessibility;
mod connection;
pub(crate) mod devtools;
mod display;
mod downloads;
mod engine_sync;
mod error;
mod extension_sidebar;
mod find;
pub(crate) mod folders;
mod input_routing;
mod lifecycle;
mod navigation;
pub(crate) mod peek;
pub(crate) mod reader;
mod selection;
pub(crate) mod shortcuts;
pub(crate) mod site_controls;
mod sleep;
mod spaces;
pub(crate) mod split;
mod state;
pub(crate) mod swipe;
pub(crate) mod tab;
mod tabs;

pub(crate) use error::Error;
#[cfg(any(test, feature = "ladybird-bridge"))]
pub(crate) use lifecycle::restores_web_page;
pub(crate) use navigation::web_address;
pub(crate) use spaces::{SpaceTarget, opens_in_containers};
pub(crate) use state::{Browser, Polled};

use crate::engine::{Command, ViewCommand};
use crate::tab::{Tab, TabId};

#[cfg(test)]
use crate::engine::{Engine, Surface};
#[cfg(test)]
use elaris_session::internal::{InternalPage, InternalRoute};

#[cfg(test)]
mod tests;
