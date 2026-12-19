// SPDX-License-Identifier: GPL-3.0-only

//! Loads `bridge/tests/accessibility.html` in the real engine, reads the page's accessibility tree
//! through the bridge, turns it into the AccessKit tree Elaris grafts under a page, and prints an
//! outline of both. With `--check` it asserts what a screen reader must be able to learn from the
//! page, and exits non-zero when it cannot.
//!
//! Run it as `bridge/README.md` runs `ladybird_smoke`, adding the example's name and `--check`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::env;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use elaris::ladybird::{AccessibilityEvent, Event, Ladybird, WebView};
use elaris::page_accessibility::{PageAccessibility, tree_id};
use elaris_ui::accesskit::{Live, Node, NodeId, Role, TreeId, TreeUpdate};

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let resource_dir = PathBuf::from(args.next().ok_or("missing Ladybird resource directory")?);
    let profile_dir = PathBuf::from(args.next().ok_or("missing profile directory")?);
    let html = PathBuf::from(args.next().ok_or("missing HTML file")?);
    let check = args.next().is_some_and(|flag| flag == "--check");
    std::fs::create_dir_all(&profile_dir)?;
    let profile_dir = profile_dir.canonicalize()?;
    let url = format!("file://{}", html.canonicalize()?.display());

    let events = Rc::new(RefCell::new(Vec::<AccessibilityEvent>::new()));
    let sink = Rc::clone(&events);
    let mut browser = Ladybird::new(Some(&resource_dir), &profile_dir, move |_, event| {
        if let Event::Accessibility(event) = event {
            sink.borrow_mut().push(event);
        }
    })?;
    let mut view = browser.create_view(1, 60.0)?;
    view.resize(900, 650, 1.0)?;
    view.set_accessibility(true)?;
    view.load(&url)?;

    let tree = tree_id(1);
    let mut page = PageAccessibility::default();
    let mut held = Held::default();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        browser.pump()?;
        for event in events.borrow_mut().drain(..) {
            page.apply(tree, event, 1.0);
        }
        held.take(page.take_updates());
        if held.find(Role::Heading, "Fixture heading").is_some() {
            break;
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for the fixture's accessibility tree".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut outline = String::new();
    held.outline(held.root, 0, &mut outline);
    print!("{outline}");
    if check {
        checks::run(&held)?;
        let mut live = Session {
            browser: &mut browser,
            events: &events,
            page: &mut page,
            held: &mut held,
            tree,
        };
        dynamic(&mut live, &mut view)?;
        println!("accessibility dynamic updates: ok");
    }
    Ok(())
}

/// What the example needs to keep reading the page while it acts on it.
struct Session<'a> {
    browser: &'a mut Ladybird,
    events: &'a RefCell<Vec<AccessibilityEvent>>,
    page: &'a mut PageAccessibility,
    held: &'a mut Held,
    tree: TreeId,
}

impl Session<'_> {
    /// Keeps pumping the engine until `done` holds of the tree, or five seconds pass.
    fn until(
        &mut self,
        what: &str,
        done: impl Fn(&Held) -> bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.browser.pump()?;
            for event in self.events.borrow_mut().drain(..) {
                if std::env::var_os("A11Y_TRACE").is_some() {
                    eprintln!("event: {event:?}");
                }
                self.page.apply(self.tree, event, 1.0);
            }
            self.held.take(self.page.take_updates());
            if done(self.held) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("accessibility fixture failed:\n  {what}").into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Acts on the page the way an assistive client does and waits for the tree to follow.
fn dynamic(live: &mut Session, view: &mut WebView) -> Result<(), Box<dyn std::error::Error>> {
    let id_of = |held: &Held, role, label: &str| held.find(role, label).map(|(id, _)| id.0 as i64);
    let more = id_of(live.held, Role::Button, "More").ok_or("no More button")?;
    view.accessibility_action(more, "press")?;
    live.until(
        "pressing More expands it and the status announces it",
        |held| {
            held.find(Role::Button, "More")
                .is_some_and(|(_, n)| n.is_expanded() == Some(true))
                && held.find(Role::Label, "Expanded").is_some()
        },
    )?;

    let name = id_of(live.held, Role::TextInput, "Name").ok_or("no Name field")?;
    view.accessibility_action(name, "focus")?;
    live.until(
        "focusing the Name field moves the page's focus to it",
        |held| held.focus == Some(NodeId(name as u64)),
    )?;

    let volume = id_of(live.held, Role::Slider, "Volume").ok_or("no Volume slider")?;
    view.accessibility_set_value(volume, 7.0)?;
    live.until("setting the slider's value shows in the tree", |held| {
        held.find(Role::Slider, "Volume")
            .is_some_and(|(_, n)| n.numeric_value() == Some(7.0))
    })?;
    Ok(())
}

/// The latest version of every node the page's updates have carried.
#[derive(Default)]
struct Held {
    root: Option<NodeId>,
    /// The node the page last reported as focused.
    focus: Option<NodeId>,
    nodes: HashMap<NodeId, Node>,
}

impl Held {
    fn take(&mut self, updates: Vec<TreeUpdate>) {
        for update in updates {
            if let Some(info) = update.tree {
                // A whole tree replaces the one held, as AccessKit does.
                self.root = Some(info.root);
                self.nodes.clear();
            }
            self.focus = Some(update.focus);
            self.nodes.extend(update.nodes);
        }
    }

    fn find(&self, role: Role, label: &str) -> Option<(NodeId, &Node)> {
        self.nodes
            .iter()
            .find(|(_, node)| node.role() == role && node.label() == Some(label))
            .map(|(id, node)| (*id, node))
    }

    fn outline(&self, id: Option<NodeId>, depth: usize, out: &mut String) {
        let Some(id) = id else { return };
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        let mut line = format!("{}{:?}", "  ".repeat(depth), node.role());
        if let Some(label) = node.label() {
            line += &format!(" {label:?}");
        }
        if let Some(value) = node.value() {
            line += &format!(" value={value:?}");
        }
        for (name, present) in [
            ("disabled", node.is_disabled()),
            ("selected", node.is_selected() == Some(true)),
            ("required", node.is_required()),
        ] {
            if present {
                line += &format!(" {name}");
            }
        }
        if let Some(expanded) = node.is_expanded() {
            line += &format!(" expanded={expanded}");
        }
        if let Some(toggled) = node.toggled() {
            line += &format!(" toggled={toggled:?}");
        }
        if let Some(level) = node.level() {
            line += &format!(" level={level}");
        }
        for (name, number) in [
            ("rows", node.row_count()),
            ("cols", node.column_count()),
            ("row", node.row_index()),
            ("col", node.column_index()),
            ("rowspan", node.row_span()),
            ("colspan", node.column_span()),
            ("pos", node.position_in_set()),
            ("size", node.size_of_set()),
        ] {
            if let Some(number) = number {
                line += &format!(" {name}={number}");
            }
        }
        if let Some(number) = node.numeric_value() {
            line += &format!(
                " range={number}/{:?}..{:?}",
                node.min_numeric_value(),
                node.max_numeric_value()
            );
        }
        if let Some(live) = node.live().filter(|live| *live != Live::Off) {
            line += &format!(" live={live:?}");
        }
        if node.is_multiselectable() {
            line += " multiselectable";
        }
        if node.is_visited() {
            line += " visited";
        }
        if let Some(language) = node.language() {
            line += &format!(" lang={language}");
        }
        if let Some(shortcut) = node.keyboard_shortcut() {
            line += &format!(" shortcut={shortcut:?}");
        }
        if node.text_selection().is_some() {
            line += " has-text-selection";
        }
        out.push_str(&line);
        out.push('\n');
        for child in node.children() {
            self.outline(Some(*child), depth + 1, out);
        }
    }
}

/// What a screen reader must be able to learn from the fixture. Each failure is listed; any
/// failure makes the example exit non-zero.
mod checks {
    use super::{Held, Live, Node, Role};

    struct Report(Vec<String>);

    impl Report {
        fn expect(&mut self, ok: bool, what: &str) {
            if !ok {
                self.0.push(what.to_owned());
            }
        }
    }

    fn nodes<'a>(held: &'a Held, role: Role, label: Option<&str>) -> Vec<&'a Node> {
        held.nodes
            .values()
            .filter(|node| node.role() == role && label.is_none_or(|l| node.label() == Some(l)))
            .collect()
    }

    pub(super) fn run(held: &Held) -> Result<(), Box<dyn std::error::Error>> {
        let mut r = Report(Vec::new());
        let one = |role, label| nodes(held, role, label).into_iter().next();

        r.expect(
            one(Role::Navigation, Some("Primary")).is_some(),
            "navigation landmark",
        );
        r.expect(
            one(Role::Heading, Some("Fixture heading")).and_then(|n| n.level()) == Some(1),
            "heading level 1",
        );
        r.expect(one(Role::Form, Some("Sign up")).is_some(), "named form");
        r.expect(
            one(Role::TextInput, Some("Name"))
                .is_some_and(|n| n.value() == Some("Ada Lovelace") && n.is_required()),
            "required text field with its value",
        );
        r.expect(
            one(Role::MultilineTextInput, Some("Bio")).is_some_and(|n| n.value().is_some()),
            "multiline field with its value",
        );
        r.expect(
            one(Role::PasswordInput, Some("Secret")).is_some(),
            "password field",
        );
        r.expect(
            one(Role::CheckBox, Some("Newsletter"))
                .and_then(|n| n.toggled())
                .is_some(),
            "checked checkbox",
        );
        r.expect(
            one(Role::Slider, Some("Volume")).is_some_and(|n| {
                n.numeric_value() == Some(3.0)
                    && n.min_numeric_value() == Some(0.0)
                    && n.max_numeric_value() == Some(10.0)
            }),
            "slider value and range",
        );
        r.expect(
            one(Role::Button, Some("More")).and_then(|n| n.is_expanded()) == Some(false),
            "collapsed disclosure button",
        );
        r.expect(one(Role::Table, Some("Grades")).is_some(), "named table");
        r.expect(
            nodes(held, Role::ColumnHeader, None).len() == 3,
            "three column headers",
        );
        r.expect(
            nodes(held, Role::RowHeader, None).len() == 2,
            "two row headers",
        );
        r.expect(nodes(held, Role::Cell, None).len() == 3, "three data cells");
        r.expect(
            one(Role::Tab, Some("Overview")).and_then(|n| n.is_selected()) == Some(true),
            "selected tab",
        );
        r.expect(one(Role::ListBox, Some("Fruit")).is_some(), "named listbox");
        r.expect(
            nodes(held, Role::Status, None)
                .iter()
                .any(|n| n.live() == Some(Live::Polite)),
            "polite status region",
        );

        r.expect(
            one(Role::Document, None).and_then(|n| n.language()) == Some("fr-CA"),
            "document language",
        );
        r.expect(
            one(Role::Link, Some("Home"))
                .and_then(|n| n.keyboard_shortcut())
                .is_some(),
            "access key on a link",
        );
        r.expect(
            one(Role::Table, Some("Grades"))
                .is_some_and(|n| n.row_count() == Some(3) && n.column_count() == Some(3)),
            "table size",
        );
        r.expect(
            one(Role::Cell, Some("absent"))
                .is_some_and(|n| n.column_index() == Some(1) && n.column_span() == Some(2)),
            "cell column and span",
        );
        r.expect(
            one(Role::Row, Some("Grace absent")).and_then(|n| n.row_index()) == Some(2),
            "row index",
        );
        r.expect(
            one(Role::ListItem, None).is_some_and(|n| n.size_of_set() == Some(3)),
            "list item set size",
        );
        r.expect(
            one(Role::Tab, Some("Details"))
                .is_some_and(|n| n.position_in_set() == Some(2) && n.size_of_set() == Some(2)),
            "tab position",
        );
        r.expect(
            one(Role::ListBox, Some("Fruit")).is_some_and(|n| n.is_multiselectable()),
            "multiselectable listbox",
        );
        r.expect(
            !held
                .nodes
                .values()
                .any(|n| n.role() == Role::Label && n.label().is_some_and(|l| l.trim().is_empty())),
            "no blank text nodes",
        );

        if r.0.is_empty() {
            println!("accessibility fixture: ok");
            return Ok(());
        }
        Err(format!("accessibility fixture failed:\n  {}", r.0.join("\n  ")).into())
    }
}
