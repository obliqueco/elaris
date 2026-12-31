// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Browser, Command, Engine, Error, InternalPage, InternalRoute, Surface, Tab, TabId, ViewCommand,
};
use crate::engine::{FakeEngine, ViewContext};
use elaris_core::context::ContextKey;

mod clipboard;
mod downloads;
mod engine;
mod extension_sidebar;
mod fetch;
mod find;
mod link_close;
mod navigation;
mod reader;
mod sleep;
mod spaces;
mod tabs;
mod views;

fn connected() -> (Browser, FakeEngine) {
    let mut browser = Browser::default();
    let (engine, fake) = Engine::fake();
    browser.connect(engine);
    (browser, fake)
}

fn sent(fake: &FakeEngine) -> Vec<Command> {
    fake.commands.try_iter().collect()
}

/// What the view does as it builds and lays out.
fn lay_out(browser: &mut Browser, size: [f32; 2], scale: f32, dark: bool) {
    browser.note_scale(scale, 1.0);
    browser.note_dark(dark);
    browser.set_viewport(size);
}

/// A browser laid out at 100x50 points, scale 1, with its commands so far read.
fn ready() -> (Browser, FakeEngine) {
    let (mut browser, fake) = connected();
    lay_out(&mut browser, [100.0, 50.0], 1.0, false);
    browser.poll();
    sent(&fake);
    (browser, fake)
}

fn is_private(context: &ViewContext) -> bool {
    matches!(context.key, ContextKey::Private(_))
}

fn view(id: TabId, command: ViewCommand) -> Command {
    Command::View(id, command)
}

fn report_document(fake: &FakeEngine, id: TabId, seq: u64, node: i64) {
    use crate::engine::{TabUpdate, Update};
    use elaris::engine_api::{AccessibilityEvent, AccessibilityNode};

    fake.updates
        .send(Update::Tab(
            id,
            TabUpdate::Accessibility(AccessibilityEvent::Tree {
                seq,
                nodes: vec![AccessibilityNode {
                    id: node,
                    role: "document".into(),
                    focused: true,
                    ..Default::default()
                }],
            }),
        ))
        .unwrap();
}

fn resize(width: i32, height: i32, scale: f64) -> ViewCommand {
    ViewCommand::Resize {
        width,
        height,
        scale,
    }
}

fn surface(browser: &Browser, id: TabId) -> Surface {
    browser.tab(id).unwrap().surface.clone()
}
