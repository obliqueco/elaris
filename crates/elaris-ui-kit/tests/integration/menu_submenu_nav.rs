use elaris_ui::{Cx, Direction, El, Env, Key, KeyEvent, Mods, Runtime, col, el, row};
use elaris_ui_kit::{Button, Kit, Menu, MenuEntry, MenuItem, root};

use crate::support::find_key as find;

fn focused<S>(rt: &Runtime<S>) -> Option<String> {
    rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key)
}

fn press<S>(rt: &mut Runtime<S>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
}

fn center<S>(rt: &Runtime<S>, key: &str) -> (f32, f32) {
    let r = find(rt, key).unwrap_or_else(|| panic!("no {key}")).target;
    (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5)
}

#[derive(Default)]
struct S {
    export_open: bool,
    /// The menu sits at the window's right edge, so its submenu flips to the left.
    right_edge: bool,
    /// The menu is modal: `on_close` dismisses it.
    modal: bool,
    menu_open: bool,
    closes: usize,
    /// The window lays out right to left.
    rtl: bool,
    picked: Vec<&'static str>,
    wrap: bool,
}

fn view(s: &S, _: &mut Cx<S>) -> El {
    let k = Kit::neutral(true);
    let mut layer = Vec::new();
    let sub = vec![
        MenuEntry::item(MenuItem::new("PDF").key("pdf")),
        MenuEntry::item(MenuItem::new("PNG").key("png")),
        MenuEntry::item(MenuItem::new("SVG").key("svg")),
        MenuEntry::item(MenuItem::new("JPEG").key("jpeg")),
        MenuEntry::item(MenuItem::new("WebP").key("webp").on_select(|s: &mut S| s.picked.push("webp"))),
    ];
    let export = MenuItem::new("Export")
        .key("export")
        .submenu(sub, s.export_open)
        .on_submenu(|s: &mut S, open| s.export_open = open);
    let mut menu = Menu::new("file")
        .trigger(Button::new("File").build(&k))
        .item(MenuItem::new("New").key("new"))
        .item(export)
        .item(MenuItem::new("Locked").key("locked").disabled(true))
        .item(MenuItem::new("Wrap").key("wrap").checked(s.wrap).on_select(|s: &mut S| {
            s.wrap = !s.wrap;
            s.picked.push("wrap");
        }))
        .item(MenuItem::new("Close").key("close").on_select(|s: &mut S| {
            s.menu_open = false;
            s.picked.push("close");
        }))
        .open(s.menu_open);
    if s.modal {
        menu = menu.on_close(|s: &mut S| {
            s.menu_open = false;
            s.closes += 1;
        });
    }
    if s.right_edge {
        menu = menu.placement(elaris_ui_kit::Placement::BottomEnd);
    }
    let trigger = menu.build(&k, &mut layer);
    let bar =
        if s.right_edge { row().w_full().child(el().grow(1.0)).child(trigger) } else { row().w_full().child(trigger) };
    let r = root(col().w_full().h_full().padding(16.0).child(bar), layer);
    if s.rtl { r.dir(Direction::Rtl) } else { r }
}

fn mount(right_edge: bool, modal: bool) -> Runtime<S> {
    mount_with(S { right_edge, modal, ..S::default() })
}

fn mount_with(state: S) -> Runtime<S> {
    let state = S { menu_open: true, ..state };
    let mut rt = Runtime::new(state, view, (800.0, 480.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt.update(|_, tx| tx.focus("export", true));
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(focused(&rt).as_deref(), Some("export"));
    rt
}

#[test]
fn arrow_keys_enter_and_leave_a_submenu() {
    let mut rt = mount(false, false);
    press(&mut rt, Key::Right);
    assert!(rt.state.export_open, "Right opens the submenu");
    assert_eq!(focused(&rt).as_deref(), Some("pdf"), "focus moves to the submenu's first item");
    press(&mut rt, Key::Down);
    assert_eq!(focused(&rt).as_deref(), Some("png"));
    press(&mut rt, Key::Left);
    assert!(!rt.state.export_open, "Left closes the submenu");
    assert_eq!(focused(&rt).as_deref(), Some("export"), "focus returns to the submenu row");
    assert!(find(&rt, "file-menu").is_some(), "the parent menu stays open");
}

#[test]
fn return_space_and_escape_on_a_submenu() {
    for key in [Key::Enter, Key::Text(" ".into())] {
        let mut rt = mount(false, false);
        press(&mut rt, key);
        assert!(rt.state.export_open);
        assert_eq!(focused(&rt).as_deref(), Some("pdf"));
        press(&mut rt, Key::Escape);
        assert!(!rt.state.export_open, "Escape closes only the submenu");
        assert_eq!(focused(&rt).as_deref(), Some("export"));
        assert!(find(&rt, "file-menu").is_some());
    }
}

#[test]
fn flipped_submenu_at_the_right_edge_keeps_right_to_open_and_left_to_close() {
    let mut rt = mount(true, false);
    press(&mut rt, Key::Right);
    assert!(rt.state.export_open, "Right opens the submenu");
    let row = find(&rt, "export").expect("export row").target;
    let sub = find(&rt, "export-sub-menu").expect("submenu").target;
    assert!(sub[0] + sub[2] <= row[0] + 0.5, "the submenu flipped to the left: sub {sub:?} vs row {row:?}");
    assert_eq!(focused(&rt).as_deref(), Some("pdf"));
    press(&mut rt, Key::Right);
    assert!(rt.state.export_open, "Right inside the submenu doesn't close it");
    press(&mut rt, Key::Left);
    assert!(!rt.state.export_open, "Left closes the submenu");
    assert_eq!(focused(&rt).as_deref(), Some("export"));
}

#[test]
fn modal_menu_escape_in_a_submenu_closes_only_the_submenu() {
    let mut rt = mount(false, true);
    assert!(find(&rt, "file-scrim").is_some(), "the modal menu has its scrim");
    press(&mut rt, Key::Right);
    assert!(rt.state.export_open);
    assert_eq!(focused(&rt).as_deref(), Some("pdf"), "focus moves into the submenu inside the modal");
    press(&mut rt, Key::Escape);
    assert!(!rt.state.export_open, "Escape closes the submenu");
    assert!(rt.state.menu_open && rt.state.closes == 0, "the parent menu stays open");
    assert!(find(&rt, "file-menu").is_some() && find(&rt, "file-scrim").is_some());
    assert_eq!(focused(&rt).as_deref(), Some("export"), "focus returns to the row inside the modal");
    press(&mut rt, Key::Escape);
    assert!(!rt.state.menu_open && rt.state.closes == 1, "a second Escape closes the menu");
}

#[test]
fn resting_pointer_waits_50_ms_to_open_and_outside_corridor_closes_immediately() {
    let mut rt = Runtime::new(S { menu_open: true, ..S::default() }, view, (800.0, 480.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    let (x, y) = center(&rt, "export");
    rt.pointer_move(x, y);
    rt.frame(0.049);
    assert!(!rt.state.export_open, "the submenu waits for 50 ms of stillness");
    rt.frame(0.002);
    assert!(rt.state.export_open, "resting on the row opens its submenu");

    let (x, y) = center(&rt, "close");
    rt.pointer_move(x, y);
    rt.frame(0.0);
    assert!(!rt.state.export_open, "a move away from the submenu corridor responds immediately");
}

#[test]
fn a_diagonal_path_crosses_sibling_rows_and_reaches_the_submenu() {
    let mut rt = Runtime::new(S { menu_open: true, ..S::default() }, view, (800.0, 480.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    open_export_by_hover(&mut rt);

    let start = center(&rt, "export");
    let target = center(&rt, "webp");
    let locked = find(&rt, "locked").expect("sibling row").target;
    let crossed_locked = (1..100).any(|step| {
        let t = step as f32 / 100.0;
        point_in_rect(line(start, target, t), locked)
    });
    assert!(crossed_locked, "the straight route passes over the next menu row");

    for step in 1..=24 {
        let point = line(start, target, step as f32 / 24.0);
        rt.pointer_move(point.0, point.1);
        rt.frame(0.005);
        assert!(rt.state.export_open, "the submenu stays open during the diagonal at step {step}");
    }
    rt.pointer_down(target.0, target.1);
    rt.pointer_up(target.0, target.1);
    rt.frame(0.0);
    assert_eq!(rt.state.picked, ["webp"], "the destination item remains clickable");
}

#[test]
fn a_diagonal_path_reaches_a_submenu_flipped_to_the_left() {
    let mut rt = Runtime::new(
        S { right_edge: true, menu_open: true, ..S::default() },
        view,
        (800.0, 480.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    open_export_by_hover(&mut rt);

    let row = find(&rt, "export").expect("export row").target;
    let submenu = find(&rt, "export-sub-menu").expect("submenu").target;
    assert!(submenu[0] + submenu[2] <= row[0] + 0.5, "the submenu flipped left: {submenu:?} vs {row:?}");

    let start = center(&rt, "export");
    let target = center(&rt, "webp");
    for step in 1..=24 {
        let point = line(start, target, step as f32 / 24.0);
        rt.pointer_move(point.0, point.1);
        rt.frame(0.005);
        assert!(rt.state.export_open, "the flipped submenu stays open at step {step}");
    }
}

#[test]
fn a_sibling_inside_the_corridor_responds_after_50_ms_of_stillness() {
    let mut rt = Runtime::new(S { menu_open: true, ..S::default() }, view, (800.0, 480.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    open_export_by_hover(&mut rt);

    let start = center(&rt, "export");
    let target = center(&rt, "webp");
    let locked = find(&rt, "locked").expect("sibling row").target;
    let t = (1..1000)
        .map(|step| step as f32 / 1000.0)
        .find(|&t| point_in_rect(line(start, target, t), locked))
        .expect("the diagonal crosses the next row");
    let stop = line(start, target, t);
    for step in 1..=20 {
        let point = line(start, stop, step as f32 / 20.0);
        rt.pointer_move(point.0, point.1);
        rt.frame(0.002);
        assert!(rt.state.export_open, "moving through the corridor does not close the submenu");
    }
    rt.frame(0.047);
    assert!(rt.state.export_open, "the row waits until the pointer has rested for 50 ms");
    rt.frame(0.002);
    assert!(!rt.state.export_open, "the item under the rested pointer responds");
}

fn line(from: (f32, f32), to: (f32, f32), t: f32) -> (f32, f32) {
    (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t)
}

fn point_in_rect(point: (f32, f32), rect: [f32; 4]) -> bool {
    point.0 >= rect[0] && point.0 <= rect[0] + rect[2] && point.1 >= rect[1] && point.1 <= rect[1] + rect[3]
}

#[test]
fn resting_on_a_disabled_row_closes_an_open_submenu() {
    let mut rt = Runtime::new(
        S { menu_open: true, export_open: true, ..S::default() },
        view,
        (800.0, 480.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    let (x, y) = center(&rt, "locked");
    rt.pointer_move(x, y);
    for _ in 0..24 {
        rt.frame(1.0 / 60.0);
    }
    assert!(!rt.state.export_open, "a disabled sibling still closes the submenu");
}

#[test]
fn right_to_left_swaps_the_arrows_as_the_chevron_does() {
    let mut rt = mount_with(S { rtl: true, ..S::default() });
    press(&mut rt, Key::Right);
    assert!(!rt.state.export_open, "Right points away from a right-to-left submenu");
    press(&mut rt, Key::Left);
    assert!(rt.state.export_open, "Left opens a right-to-left submenu");
    let row = find(&rt, "export").expect("export row").target;
    let sub = find(&rt, "export-sub-menu").expect("submenu").target;
    assert!(sub[0] + sub[2] <= row[0] + 0.5, "the submenu opens on the left: sub {sub:?} vs row {row:?}");
    assert_eq!(focused(&rt).as_deref(), Some("pdf"));
    press(&mut rt, Key::Left);
    assert!(rt.state.export_open, "Left inside a right-to-left submenu doesn't close it");
    press(&mut rt, Key::Right);
    assert!(!rt.state.export_open, "Right closes a right-to-left submenu");
    assert_eq!(focused(&rt).as_deref(), Some("export"));
}

fn open_export_by_hover(rt: &mut Runtime<S>) {
    let (x, y) = center(rt, "export");
    rt.pointer_move(x, y);
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.export_open, "hover opened the submenu");
}

#[test]
fn dismissing_the_menu_closes_its_submenus() {
    // Escape on the parent menu, with focus on the row of a submenu the pointer opened.
    let mut rt = mount(false, true);
    open_export_by_hover(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some("export"));
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.closes, 1, "Escape on the menu dismissed it");
    assert!(!rt.state.export_open, "Escape on the menu closed its submenu too");

    // A press outside after hovering a submenu open.
    let mut rt = mount_with(S { modal: true, ..S::default() });
    open_export_by_hover(&mut rt);
    rt.pointer_move(700.0, 400.0);
    rt.pointer_down(700.0, 400.0);
    rt.pointer_up(700.0, 400.0);
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.closes, 1, "the outside press dismissed the menu");
    assert!(!rt.state.export_open, "the outside press closed the submenu too");
    rt.update(|s, _| s.menu_open = true);
    // Long enough for the old submenu's close fade to finish.
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert!(find(&rt, "file-menu").is_some(), "the menu reopened");
    assert!(find(&rt, "export-sub-menu").is_none(), "the menu reopens with its submenu closed");
}

#[test]
fn picking_an_item_closes_submenus_but_a_checkbox_keeps_them() {
    let mut rt = mount_with(S { export_open: true, ..S::default() });
    rt.update(|_, tx| tx.focus("wrap", true));
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
    press(&mut rt, Key::Text(" ".into()));
    assert_eq!(rt.state.picked, ["wrap"]);
    assert!(rt.state.export_open, "a checkbox pick leaves the submenu open");

    rt.update(|_, tx| tx.focus("close", true));
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.picked, ["wrap", "close"]);
    assert!(!rt.state.menu_open && !rt.state.export_open, "picking an item closes the submenu with the menu");
}
