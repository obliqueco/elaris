// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::{Env, Mods, PhysicalInput, Runtime};

use super::*;
use crate::ui::{horizontal_tabs, theme};
use elaris_core::settings::{NewTabPosition, TabLayout};

/// A window with a tab for each letter of `pinned`, then of `regular`, showing the first regular
/// one.
struct Tabs {
    runtime: Runtime<AppState>,
    ids: Vec<(char, TabId)>,
}

impl Tabs {
    fn new(
        pinned: &str,
        regular: &str,
        arrange: impl FnOnce(&mut AppState, &dyn Fn(char) -> TabId),
    ) -> Self {
        let mut names = regular.chars().chain(pinned.chars());
        let first = names.next().unwrap();
        let mut state = AppState::new(Some(&format!("{first}.example")));
        let mut ids = vec![(first, state.browser.active_tab().unwrap().id())];
        for name in names {
            let id = state.browser.open_tab(&format!("{name}.example")).unwrap();
            ids.push((name, id));
        }
        let lookup = |name: char| ids.iter().find(|(other, _)| *other == name).unwrap().1;
        for (index, name) in pinned.chars().enumerate() {
            state
                .browser
                .move_tab_to(lookup(name), TabSection::Pinned, index)
                .unwrap();
        }
        state.activate(lookup(first));
        arrange(&mut state, &lookup);
        let mut runtime =
            Runtime::new(state, crate::ui::view, (960.0, 760.0), Env::new(false, 1.0));
        runtime.on_key = Some(crate::shortcuts::on_key);
        settle(&mut runtime);
        Self { runtime, ids }
    }

    fn id(&self, name: char) -> TabId {
        self.ids.iter().find(|(other, _)| *other == name).unwrap().1
    }

    fn section(&self, section: TabSection) -> String {
        self.runtime
            .state
            .browser
            .section_tabs(section)
            .map(|tab| self.ids.iter().find(|(_, id)| *id == tab.id()).unwrap().0)
            .collect()
    }

    /// The pinned tabs, then the regular ones.
    fn order(&self) -> [String; 2] {
        [TabSection::Pinned, TabSection::Regular].map(|section| self.section(section))
    }

    fn select(&mut self, names: &str) {
        self.runtime.state.tab_selection = names.chars().map(|name| self.id(name)).collect();
    }

    fn selects(&self, names: &str) -> bool {
        let selection = &self.runtime.state.tab_selection;
        selection.len() == names.len()
            && names.chars().all(|name| selection.contains(&self.id(name)))
    }

    fn horizontal(&self) -> bool {
        self.runtime.state.settings.tab_layout == TabLayout::Horizontal
    }

    fn key(&self, name: char) -> String {
        let id = self.id(name);
        if self.horizontal() {
            horizontal_tabs::key(id)
        } else if self.section(TabSection::Favourite).contains(name) {
            format!("favourite-{}", id.raw())
        } else {
            format!("tab-{}", id.raw())
        }
    }

    fn find(&self, key: &str) -> Option<[f32; 4]> {
        self.runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key) && !element.exiting)
            .map(|element| element.rect)
    }

    fn rect(&self, key: &str) -> [f32; 4] {
        self.find(key).unwrap_or_else(|| panic!("missing {key}"))
    }

    /// The boxes a dragged selection lands in, and how strongly each shows.
    fn boxes(&self) -> Vec<([f32; 4], f32)> {
        self.runtime
            .elements()
            .into_iter()
            .filter(|element| {
                let key = element.key.as_deref().unwrap_or_default();
                key.contains("-drop-box-") && element.opacity > 0.0
            })
            .map(|element| (element.rect, element.opacity))
            .collect()
    }

    fn center(&self, key: &str) -> [f32; 2] {
        let [x, y, w, h] = self.rect(key);
        [x + w / 2.0, y + h / 2.0]
    }

    /// `names` in the order the list shows them. The room a drag opens stands for the tabs it
    /// moves.
    fn shown(&self, names: &str) -> String {
        let axis = usize::from(!self.horizontal());
        let mut shown: Vec<char> = names.chars().collect();
        shown.sort_by(|a, b| {
            let along = |name: &char| self.center(&self.key(*name))[axis];
            along(a).total_cmp(&along(b))
        });
        shown.into_iter().collect()
    }

    fn click(&mut self, name: char, mods: Mods) {
        let [x, y] = self.center(&self.key(name));
        self.runtime.physical_input(PhysicalInput::Modifiers(mods));
        self.runtime.frame(0.0);
        self.runtime.pointer_move(x, y);
        self.runtime.pointer_down(x, y);
        self.runtime.pointer_up(x, y);
        self.runtime.frame(0.0);
        self.runtime
            .physical_input(PhysicalInput::Modifiers(Mods::default()));
        settle(&mut self.runtime);
    }

    fn press(&mut self, name: char) {
        let [x, y] = self.center(&self.key(name));
        self.runtime.pointer_move(x, y);
        self.runtime.pointer_down(x, y);
        self.runtime.frame(0.0);
    }

    fn drag_to(&mut self, [x, y]: [f32; 2]) {
        self.runtime.pointer_move(x, y);
        self.runtime.frame(1.0 / 60.0);
        assert!(self.runtime.state.tab_drag.is_dragging());
    }

    /// Rests the pointer at one place for a second.
    fn hold(&mut self, at: [f32; 2]) {
        for _ in 0..60 {
            self.drag_to(at);
        }
    }

    /// Rests on the far end of `name`'s row, past any room the drag opens above the lists, and
    /// returns where the pointer ends up.
    fn hold_past(&mut self, name: char) -> [f32; 2] {
        let mut at = [0.0; 2];
        for _ in 0..60 {
            let [x, y, w, h] = self.rect(&self.key(name));
            at = if self.horizontal() {
                [x + w * 0.75, y + h / 2.0]
            } else {
                [x + w / 2.0, y + h * 0.75]
            };
            self.drag_to(at);
        }
        at
    }

    fn drop_past(&mut self, name: char) {
        let at = self.hold_past(name);
        self.release(at);
    }

    fn release(&mut self, [x, y]: [f32; 2]) {
        self.runtime.pointer_up(x, y);
        settle(&mut self.runtime);
        settle(&mut self.runtime);
        assert!(!self.runtime.state.tab_drag.is_dragging());
    }
}

/// Whether each of `boxes` lies on the slot beside it in `slots`, give or take rounding.
fn cover(boxes: &[[f32; 4]], slots: &[[f32; 4]]) -> bool {
    boxes.len() == slots.len()
        && boxes
            .iter()
            .flatten()
            .zip(slots.iter().flatten())
            .all(|(a, b)| (a - b).abs() < 0.1)
}

fn command() -> Mods {
    Mods {
        cmd: true,
        ctrl: !cfg!(target_os = "macos"),
        logo: cfg!(target_os = "macos"),
        ..Mods::default()
    }
}

/// A point over the page, where no tab list takes a drop.
const PAGE: [f32; 2] = [480.0, 400.0];

#[test]
fn separately_selected_tabs_gather_in_order_where_the_box_opens() {
    let cases = [
        // The held tab, the row it is dragged past, and the order shown then and after
        // the drop.
        ('A', 'F', "BDFACEG"),
        ('C', 'F', "BDFACEG"),
        ('E', 'F', "BDFACEG"),
        ('A', 'C', "BACEDFG"),
        ('E', 'C', "BACEDFG"),
    ];
    for (pressed, past, order) in cases {
        let case = format!("{pressed} past {past}");
        let mut tabs = Tabs::new("P", "ABCDEFG", |_, _| {});
        tabs.click('C', command());
        tabs.click('E', command());
        assert!(tabs.selects("ACE"));

        tabs.press(pressed);
        let at = tabs.hold_past(past);
        assert_eq!(tabs.shown("ABCDEFG"), order, "{case}");
        assert_eq!(tabs.order(), ["P", "ABCDEFG"], "{case}");
        assert!(tabs.find("tab-drag-visual").is_some(), "{case}");

        tabs.release(at);
        assert_eq!(tabs.order(), ["P", order], "{case}");
        assert_eq!(tabs.shown("ABCDEFG"), order, "{case}");
        assert_eq!(tabs.find("tab-drag-visual"), None, "{case}");
    }
}

/// Whichever of the four is held, each has a box, so the rows around them already lie where the
/// drop leaves them.
#[test]
fn four_selected_tabs_open_four_boxes() {
    const BADGE: &str = "tab-drag-count";
    for pressed in ['A', 'C', 'E', 'G'] {
        let mut tabs = Tabs::new("P", "ABCDEFGHIJ", |_, _| {});
        tabs.select("GECA");
        assert_eq!((tabs.boxes().len(), tabs.find(BADGE)), (0, None));
        tabs.press(pressed);
        let at = tabs.hold_past('H');

        let boxes: Vec<_> = tabs.boxes().into_iter().map(|(rect, _)| rect).collect();
        let slots = ['A', 'C', 'E', 'G'].map(|name| tabs.rect(&tabs.key(name)));
        assert!(cover(&boxes, &slots), "{pressed}: {boxes:?} {slots:?}");
        for pair in boxes.windows(2) {
            assert_eq!(pair[0][3], theme::ROW_HEIGHT);
            let apart = pair[1][1] - pair[0][1];
            assert!((apart - theme::ROW_HEIGHT - theme::TAB_GAP).abs() < 0.1);
        }
        let [card_x, card_y, card_w, card_h] = tabs.rect("tab-drag-visual");
        let [x, y, w, h] = tabs.rect(BADGE);
        assert!(x > card_x && x + w < card_x + card_w, "{pressed}");
        assert!(y > card_y && y + h < card_y + card_h, "{pressed}");

        assert_eq!(tabs.order(), ["P", "ABCDEFGHIJ"]);
        let places =
            |tabs: &Tabs| ['B', 'D', 'F', 'H', 'I', 'J'].map(|name| tabs.rect(&tabs.key(name)));
        let before = places(&tabs);
        tabs.runtime.pointer_up(at[0], at[1]);
        tabs.runtime.frame(1.0 / 60.0);
        let badge = |element: &elaris_ui::ElementInfo| element.key.as_deref() == Some(BADGE);
        assert!(!tabs.runtime.elements().iter().any(badge), "{pressed}");
        tabs.release(at);
        assert_eq!(tabs.order(), ["P", "BDFHACEGIJ"], "{pressed}");
        assert_eq!(places(&tabs), before, "{pressed}");
        assert_eq!((tabs.boxes().len(), tabs.find(BADGE)), (0, None));

        tabs.press('B');
        tabs.hold_past('H');
        assert_eq!((tabs.boxes().len(), tabs.find(BADGE)), (0, None));
    }
}

/// The four boxes show together from the first frame of the drag and keep their distance on every
/// frame after it, however fast the pointer turns back or changes section.
#[test]
fn drop_boxes_move_as_one() {
    for horizontal in [false, true] {
        let mut tabs = Tabs::new("PQR", "ABCDEFGHIJ", |state, _| {
            if horizontal {
                state.set_tab_layout(TabLayout::Horizontal);
            }
        });
        tabs.select("ACEG");
        let axis = usize::from(!horizontal);
        let [list, start, pinned] = ['J', 'B', 'Q'].map(|name| tabs.center(&tabs.key(name)));
        tabs.press('G');
        tabs.drag_to(list);
        // Nothing of the rows picked up lingers over the boxes.
        let lingers = |element: &elaris_ui::ElementInfo| {
            element.exiting && element.opacity > 0.0
                || ['A', 'C', 'E'].iter().any(|name| {
                    element.key.as_deref() == Some(&tabs.key(*name)) && element.fill.a > 0.0
                })
        };
        assert!(!tabs.runtime.elements().iter().any(lingers));
        let mut travelled = false;
        for frames in [1, 2, 5, 12] {
            for at in [list, start, pinned, start, list, pinned] {
                let mut last = None;
                for frame in 0..frames {
                    tabs.drag_to(at);
                    let boxes = tabs.boxes();
                    let case = format!("horizontal {horizontal}, {frame} of {frames}: {boxes:?}");
                    assert_eq!(boxes.len(), 4, "{case}");
                    let pitch = boxes[0].0[axis + 2] + theme::TAB_GAP;
                    for pair in boxes.windows(2) {
                        let apart = pair[1].0[axis] - pair[0].0[axis];
                        assert!((apart - pitch).abs() < 0.1, "{case}");
                        assert_eq!(pair[0].1, pair[1].1, "{case}");
                    }
                    let place = boxes[0].0[axis];
                    travelled |= last.is_some_and(|last: f32| (last - place).abs() > 1.0);
                    last = Some(place);
                }
            }
        }
        assert!(travelled, "horizontal {horizontal}");
        tabs.runtime.pointer_up(pinned[0], pinned[1]);
        tabs.runtime.frame(1.0 / 60.0);
        assert_eq!(tabs.boxes(), []);
    }
}

/// When the drop moves along a list, a selection's boxes glide there as a single tab's box does.
/// Under Reduce Motion both go from one place to the next with nothing in between.
#[test]
fn drop_boxes_glide_like_a_single_tabs_box() {
    for (horizontal, reduced, selected) in [false, true].into_iter().flat_map(|horizontal| {
        [false, true].into_iter().flat_map(move |reduced| {
            ["", "ACEG"].map(move |selected| (horizontal, reduced, selected))
        })
    }) {
        let mut tabs = Tabs::new("P", "ABCDEFGH", |state, _| {
            state.settings.reduce_motion = reduced;
            if horizontal {
                state.set_tab_layout(TabLayout::Horizontal);
            }
        });
        tabs.select(selected);
        let axis = usize::from(!horizontal);
        // Off the middle of the row, where the box could open on either side of it.
        let mut start = tabs.center(&tabs.key('B'));
        start[axis] -= tabs.rect(&tabs.key('B'))[axis + 2] / 4.0;
        let place = |tabs: &Tabs| {
            if selected.is_empty() {
                return tabs.rect(&tabs.key('G'));
            }
            let boxes = tabs.boxes();
            assert_eq!(boxes.len(), 4);
            for pair in boxes.windows(2) {
                let apart = pair[1].0[axis] - pair[0].0[axis];
                let pitch = pair[0].0[axis + 2] + theme::TAB_GAP;
                assert!((apart - pitch).abs() < 0.1, "{boxes:?}");
            }
            boxes[0].0
        };
        tabs.press('G');
        tabs.hold_past('H');
        let from = place(&tabs);
        let pitch = from[axis + 2] + theme::TAB_GAP;
        let mut places = vec![from[axis]];
        for _ in 0..60 {
            tabs.drag_to(start);
            places.push(place(&tabs)[axis]);
        }

        let case = format!("horizontal {horizontal}, reduced {reduced}, {selected:?}: {places:?}");
        let travel = places[0] - places[60];
        assert!(travel > 2.0 * pitch, "{case}");
        let between = places.iter().any(|place| {
            let rows = (places[0] - place) / pitch;
            (rows - rows.round()).abs() > 0.05
        });
        assert_eq!(between, !reduced, "{case}");
        if !reduced {
            let jumps = |pair: &[f32]| (pair[0] - pair[1]).abs() > travel / 2.0;
            assert!(!places.windows(2).any(jumps), "{case}");
        }
    }
}

/// Pinned icons and the strip open as many slots, so their other tabs stay put on release too.
#[test]
fn tiles_and_the_strip_make_room_before_the_drop() {
    for horizontal in [false, true] {
        let mut tabs = Tabs::new("PQR", "ABCDEFG", |state, _| {
            if horizontal {
                state.set_tab_layout(TabLayout::Horizontal);
            } else {
                state.set_pinned_tabs_grid(true);
            }
        });
        tabs.select("BDEF");
        let at = tabs.center(&tabs.key('P'));
        tabs.press('D');
        tabs.hold([at[0] - 8.0, at[1]]);
        let boxes: Vec<_> = tabs.boxes().into_iter().map(|(rect, _)| rect).collect();
        let peers = ['B', 'E', 'F'].map(|name| tabs.rect(&tabs.key(name)));
        assert_eq!(boxes.len(), 4, "horizontal {horizontal}");
        let covered = [boxes[0], boxes[2], boxes[3]];
        assert!(cover(&covered, &peers), "{covered:?} {peers:?}");
        let places =
            |tabs: &Tabs| ['P', 'Q', 'R', 'A', 'C', 'G'].map(|name| tabs.rect(&tabs.key(name)));
        let before = places(&tabs);
        tabs.release([at[0] - 8.0, at[1]]);
        assert_eq!(tabs.order(), ["BDEFPQR", "ACG"]);
        assert_eq!(places(&tabs), before, "horizontal {horizontal}");
    }
}

#[test]
fn a_selection_across_sections_moves_to_the_one_it_drops_in() {
    let mut tabs = Tabs::new("PQR", "XYZ", |_, _| {});
    tabs.select("QRY");
    tabs.press('R');
    tabs.drop_past('X');
    assert_eq!(tabs.order(), ["P", "XQRYZ"]);

    tabs.select("QY");
    tabs.press('Y');
    tabs.drop_past('P');
    assert_eq!(tabs.order(), ["PQY", "XRZ"]);
}

#[test]
fn every_pinned_tab_can_leave_together() {
    for grid in [false, true] {
        let mut tabs = Tabs::new("PQR", "XY", |state, _| state.set_pinned_tabs_grid(grid));
        tabs.select("PQR");
        tabs.press('Q');
        tabs.drop_past('X');
        assert_eq!(tabs.order(), ["", "XPQRY"], "grid {grid}");
    }
}

/// The emptied section keeps no gap or divider, whether or not it holds the press, so the drop
/// moves no row.
#[test]
fn the_list_keeps_no_room_for_pins_that_all_leave() {
    let mut shifts = Vec::new();
    for grid in [false, true] {
        for favourite in [false, true] {
            for bottom in [false, true] {
                for (regular, selected, pressed) in [
                    ("ABCD", "PQR", 'Q'),
                    ("", "PQR", 'Q'),
                    ("ABCD", "PQRB", 'B'),
                ] {
                    let case = format!(
                        "grid {grid}, favourite {favourite}, bottom {bottom}, regular {regular:?}, \
                         {pressed} of {selected}"
                    );
                    let mut tabs = Tabs::new("PQR", &format!("{regular}F"), |state, id| {
                        state.set_pinned_tabs_grid(grid);
                        if bottom {
                            state.settings.new_tab_position = NewTabPosition::Bottom;
                        }
                        if favourite {
                            let browser = &mut state.browser;
                            browser
                                .move_tab_to(id('F'), TabSection::Favourite, 0)
                                .unwrap();
                        } else {
                            state.browser.close_tab(id('F'));
                        }
                        state.activate(id('R'));
                    });
                    let stay = regular.replace(|name: char| selected.contains(name), "");
                    let places = |tabs: &Tabs| -> Vec<_> {
                        let rects = stay.chars().map(|name| tabs.rect(&tabs.key(name)));
                        rects.collect()
                    };
                    tabs.select(selected);
                    tabs.press(pressed);
                    let blank = [100.0, 600.0];
                    tabs.hold(blank);
                    let held = places(&tabs);
                    let boxes: Vec<_> = tabs.boxes().into_iter().map(|(rect, _)| rect).collect();
                    assert_eq!(boxes.len(), selected.len(), "{case}");

                    tabs.runtime.pointer_up(blank[0], blank[1]);
                    tabs.runtime.frame(1.0 / 60.0);
                    let first = places(&tabs);
                    settle(&mut tabs.runtime);
                    let order = format!("{stay}{selected}");
                    assert_eq!(tabs.order(), ["", order.as_str()], "{case}");
                    let slots: Vec<_> = selected
                        .chars()
                        .map(|name| tabs.rect(&tabs.key(name)))
                        .collect();
                    if !cover(&first, &held)
                        || !cover(&places(&tabs), &held)
                        || !cover(&boxes, &slots)
                    {
                        let shift = slots[0][1] - boxes[0][1];
                        shifts.push(format!("{case}: {shift}"));
                    }
                }
            }
        }
    }
    assert!(shifts.is_empty(), "{shifts:#?}");
}

/// The press lives on in the emptied section, which takes no room but still takes the tabs back.
#[test]
fn the_strip_keeps_no_room_for_pins_that_all_leave() {
    for full in [false, true] {
        let mut tabs = Tabs::new("PQ", "ABCD", |state, _| {
            state.set_tab_layout(TabLayout::Horizontal);
            state.settings.horizontal_full_pinned_tabs = full;
        });
        let start = tabs.rect("horizontal-pinned");
        let places = |tabs: &Tabs| ['A', 'B', 'C', 'D'].map(|name| tabs.rect(&tabs.key(name)));
        tabs.select("PQ");

        tabs.press('Q');
        tabs.hold_past('B');
        assert_eq!(tabs.rect("horizontal-pinned")[2], 0.0);
        let back = [start[0] + 2.0, start[1] + start[3] / 2.0];
        tabs.hold(back);
        assert!(tabs.rect("horizontal-pinned")[2] > 0.0);
        tabs.release(back);
        assert_eq!(tabs.order(), ["PQ", "ABCD"]);

        tabs.press('P');
        let at = tabs.hold_past('B');
        let held = places(&tabs);
        assert_eq!(held[0][0], start[0]);
        tabs.release(at);
        assert_eq!(tabs.order(), ["", "ABPQCD"]);
        assert!(cover(&places(&tabs), &held), "{held:?}");
    }
}

/// Pinned leaves the strip with its tabs, so Regular takes the drop where Pinned was. Pinned takes
/// drops again once the tabs are back in it.
#[test]
fn pins_that_left_the_strip_take_no_drop_where_they_were() {
    for full in [false, true] {
        let mut tabs = Tabs::new("PQR", "ABCD", |state, _| {
            state.set_tab_layout(TabLayout::Horizontal);
            state.settings.horizontal_full_pinned_tabs = full;
        });
        let [x, y, w, h] = tabs.rect(&tabs.key('P'));
        let first_pin = [x + w / 4.0, y + h / 2.0];
        tabs.select("PQRB");

        tabs.press('B');
        tabs.hold_past('C');
        assert_eq!(tabs.find("horizontal-pinned"), None);
        tabs.hold(first_pin);
        assert_eq!(tabs.find("horizontal-pinned"), None);
        tabs.release(first_pin);
        assert_eq!(tabs.order(), ["", "PQRBACD"], "full {full}");

        for (index, name) in ['P', 'Q', 'R'].into_iter().enumerate() {
            let id = tabs.id(name);
            let browser = &mut tabs.runtime.state.browser;
            browser.move_tab_to(id, TabSection::Pinned, index).unwrap();
        }
        settle(&mut tabs.runtime);
        tabs.press('B');
        tabs.hold_past('C');
        tabs.hold(PAGE);
        tabs.hold(first_pin);
        tabs.release(first_pin);
        assert_eq!(tabs.section(TabSection::Regular), "ACD", "full {full}");
    }
}

/// On a strip too narrow for every title, the tabs share the room by where the drag puts them.
#[test]
fn a_crowded_strip_keeps_its_widths_through_the_drop() {
    use TabSection::{Favourite, Regular};
    for (selected, pressed, section) in [
        ("ABC", 'C', Regular),
        ("ABC", 'A', Regular),
        ("ABC", 'C', Favourite),
        ("CE", 'C', Favourite),
        ("CE", 'C', Regular),
    ] {
        for all_titles in [false, true] {
            let case = format!("{selected} by {pressed} to {section:?}, all titles {all_titles}");
            let mut tabs = Tabs::new("", "DABCEFGHIJKL", |state, id| {
                state.set_tab_layout(TabLayout::Horizontal);
                state.settings.split_all_titles = all_titles;
                for (index, name) in ['A', 'G'].into_iter().enumerate() {
                    state
                        .browser
                        .move_tab_to(id(name), Favourite, index)
                        .unwrap();
                }
                state.activate(id('A'));
                state.place_split_tab(id('B'), 1);
            });
            tabs.select(selected);
            tabs.press(pressed);
            let at = if section == Regular {
                tabs.hold_past('H')
            } else {
                let at = tabs.center(&tabs.key('G'));
                tabs.hold(at);
                at
            };
            let places =
                |tabs: &Tabs| ['D', 'F', 'H', 'I', 'L'].map(|name| tabs.rect(&tabs.key(name)));
            let held = places(&tabs);
            assert!(held[0][2] < theme::HORIZONTAL_TAB_MIN, "{case}: {held:?}");
            tabs.release(at);
            assert!(tabs.section(section).contains(pressed), "{case}");
            let now = places(&tabs);
            assert!(cover(&now, &held), "{case}: {held:?} then {now:?}");
        }
    }
}

/// Lowering the pane limit changes how many rows a split fills. A drag of that split ends there;
/// one of other tabs goes on.
#[test]
fn a_selection_whose_split_breaks_up_mid_drag_stays_put() {
    for (selected, order) in [("ABCD", "ABCDEFG"), ("DE", "ABCFGDE")] {
        for polled in [false, true] {
            let case = format!("{selected}, polled {polled}");
            let mut tabs = Tabs::new("P", "ABCDEFG", |state, id| {
                state.browser.split_view_limit = 3;
                state.browser.place_split(id('B'), 1);
                assert!(state.browser.add_split_pane(false));
                state.browser.place_split(id('C'), 2);
            });
            tabs.select(selected);
            tabs.press('D');
            let mut at = tabs.hold_past('G');
            let load = elaris_core::config::parse("[split_view]\nmax_panes = 2").unwrap();
            tabs.runtime
                .update(|state, tx| state.apply_config_load(load, 0, tx));
            if polled {
                tabs.runtime.poll = Some(crate::app::poll);
                tabs.runtime.frame(1.0 / 60.0);
                let goes_on = selected == "DE";
                assert_eq!(tabs.runtime.state.tab_drag.is_dragging(), goes_on, "{case}");
                assert_eq!(tabs.boxes().len(), if goes_on { 2 } else { 0 }, "{case}");
                if goes_on {
                    at = tabs.hold_past('G');
                }
            }
            tabs.release(at);
            assert_eq!(tabs.order(), ["P", order], "{case}");
            assert!(tabs.selects(selected), "{case}");
        }
    }
}

/// Drags A, B and D by `held` while the split of A and B changes under them.
fn a_changed_split_ends_the_drag(held: char) {
    for joins in [true, false] {
        for polled in [false, true] {
            let case = format!("{held} held, joins {joins}, polled {polled}");
            let mut tabs = Tabs::new("P", "ABCDEFG", |state, id| {
                state.browser.split_view_limit = 3;
                state.browser.place_split(id('B'), 1);
            });
            tabs.select("ABD");
            tabs.press(held);
            let at = tabs.hold_past('G');
            let [a, c] = ['A', 'C'].map(|name| tabs.id(name));
            let browser = &mut tabs.runtime.state.browser;
            if joins {
                browser.split_to_edge(c, false);
                assert_eq!(browser.split_members(a).len(), 3);
            } else {
                browser.swap_split_of(a);
            }
            let order = tabs.order();
            if polled {
                tabs.runtime.poll = Some(crate::app::poll);
                tabs.runtime.frame(1.0 / 60.0);
                assert!(!tabs.runtime.state.tab_drag.is_dragging(), "{case}");
                assert_eq!(tabs.boxes().len(), 0, "{case}");
            }
            tabs.release(at);
            assert_eq!(tabs.order(), order, "{case}");
            assert!(tabs.selects("ABD"), "{case}");
        }
    }
}

#[test]
fn a_drag_ends_as_the_held_split_changes() {
    a_changed_split_ends_the_drag('A');
}

#[test]
fn a_drag_ends_as_another_selected_split_changes() {
    a_changed_split_ends_the_drag('D');
}

/// One pane of a scattered split drags alone, whatever other splits do meanwhile.
#[test]
fn a_drag_goes_on_past_changes_to_splits_it_does_not_move_whole() {
    let mut tabs = Tabs::new("PA", "BCDEFG", |state, id| {
        state.browser.place_split(id('A'), 1);
        state.browser.park_split();
        state.activate(id('E'));
        state.browser.place_split(id('F'), 1);
    });
    tabs.runtime.poll = Some(crate::app::poll);
    tabs.select("BD");
    tabs.press('D');
    tabs.hold_past('G');
    let e = tabs.id('E');
    tabs.runtime.state.browser.swap_split_of(e);
    tabs.drop_past('G');
    assert_eq!(tabs.section(TabSection::Pinned), "PA");
    assert!(tabs.section(TabSection::Regular).ends_with("GBD"));
    assert_eq!(
        tabs.runtime.state.browser.split_members(tabs.id('A')).len(),
        2
    );
}

/// The emptied Pinned section that keeps the press lies between the favourites and the regular
/// tabs, which a divider still parts.
#[test]
fn the_strip_parts_favourites_from_regular_tabs_as_the_pins_leave() {
    let mut tabs = Tabs::new("PQR", "ABCDG", |state, id| {
        state.set_tab_layout(TabLayout::Horizontal);
        state
            .browser
            .move_tab_to(id('G'), TabSection::Favourite, 0)
            .unwrap();
    });
    let [x, y, _, h] = tabs.rect("horizontal-pinned");
    let edge = [x + 2.0, y + h / 2.0];
    let places = |tabs: &Tabs| ['G', 'A', 'C', 'D'].map(|name| tabs.rect(&tabs.key(name)));
    let start = places(&tabs);
    tabs.select("PQRB");

    tabs.press('Q');
    tabs.hold_past('C');
    tabs.hold(edge);
    tabs.release(edge);
    assert_eq!(tabs.order(), ["PQRB", "ACD"]);

    tabs.press('Q');
    let at = tabs.hold_past('C');
    let held = places(&tabs);
    assert_eq!(held[0], start[0]);
    assert!(tabs.find("horizontal-divider-regular").is_some());
    tabs.release(at);
    assert_eq!(tabs.order(), ["", "ACPQRBD"]);
    let now = places(&tabs);
    assert!(cover(&now, &held), "{held:?} then {now:?}");
}

#[test]
fn a_selected_split_moves_whole_whichever_row_is_held() {
    for pressed in ['A', 'D'] {
        let mut tabs = Tabs::new("P", "ABCDE", |state, id| {
            state.place_split_tab(id('B'), 1);
            state.activate(id('A'));
        });
        tabs.select("AD");
        tabs.press(pressed);
        tabs.drop_past('P');
        assert_eq!(tabs.order(), ["PABD", "CE"], "pressed {pressed}");
        let pair = [tabs.id('A'), tabs.id('B')];
        assert_eq!(
            crate::ui::split_tabs::members(&tabs.runtime.state, TabSection::Pinned, pair[1]),
            Some(pair.to_vec())
        );
    }
}

/// With one pane in favourites, the split's other rows stand apart in the list, so a selection takes
/// just the rows it names. A row dragged alone still brings the partner beside it.
#[test]
fn a_selection_leaves_an_unselected_partner_of_a_scattered_split() {
    for (selected, pressed, order) in [("AD", 'D', ["PAD", "BE"]), ("", 'A', ["PAB", "DE"])] {
        let mut tabs = Tabs::new("P", "ABCDE", |state, id| {
            state.browser.split_view_limit = 3;
            state.browser.place_split(id('B'), 1);
            assert!(state.browser.add_split_pane(false));
            state.browser.place_split(id('C'), 2);
            state
                .browser
                .move_tab_to(id('C'), TabSection::Favourite, 0)
                .unwrap();
        });
        let split = ['A', 'B', 'C'].map(|name| tabs.id(name));
        tabs.select(selected);
        tabs.press(pressed);
        tabs.drop_past('P');
        assert_eq!(tabs.order(), order, "{selected:?}");
        assert_eq!(tabs.section(TabSection::Favourite), "C");
        let browser = &tabs.runtime.state.browser;
        assert_eq!(browser.split_members(split[0]), split);
    }
}

/// Tabs A to H with A and B in one split, where A, G and H are in `section` and the rest are regular.
/// P is pinned, as a drag shows the pin spot over the regular tabs when none is.
fn split_between(section: TabSection, arrange: impl FnOnce(&mut AppState)) -> Tabs {
    Tabs::new("P", "DABCEFGH", |state, id| {
        state.activate(id('A'));
        state.place_split_tab(id('B'), 1);
        state.activate(id('D'));
        for (index, name) in ['A', 'G', 'H'].into_iter().enumerate() {
            state.browser.move_tab_to(id(name), section, index).unwrap();
        }
        arrange(state);
    })
}

/// The split shows as one item where all its tabs land together, so it gets one box there.
#[test]
fn a_split_that_a_selection_brings_together_lands_in_one_box() {
    use TabSection::{Favourite, Pinned, Regular};
    type Arrange = fn(&mut AppState);
    let layouts: [(&str, Arrange); 3] = [
        ("list", |_| {}),
        ("grid", |state| state.set_pinned_tabs_grid(true)),
        ("strip", |state| state.set_tab_layout(TabLayout::Horizontal)),
    ];
    for (layout, arrange) in layouts {
        for (from, onto, rest) in [
            (Favourite, 'H', "GH"),
            (Favourite, 'E', "DEF"),
            (Pinned, 'H', "GH"),
            (Pinned, 'E', "DEF"),
        ] {
            for pressed in ['A', 'B', 'C'] {
                let case = format!("{layout}: {pressed} from {from:?} onto {onto}");
                let mut tabs = split_between(from, arrange);
                tabs.select("ABC");
                tabs.press(pressed);
                let at = if layout != "strip" && (from, onto) == (Favourite, 'H') {
                    // Favourites pick the nearest place in a grid that stays put, where following
                    // H would never rest.
                    let at = tabs.center(&tabs.key(onto));
                    tabs.hold(at);
                    at
                } else {
                    tabs.hold_past(onto)
                };
                let places = |tabs: &Tabs| -> Vec<_> {
                    let rects = rest.chars().map(|name| tabs.rect(&tabs.key(name)));
                    rects.collect()
                };
                let held = places(&tabs);
                let boxes: Vec<_> = tabs.boxes().into_iter().map(|(rect, _)| rect).collect();
                assert_eq!(boxes.len(), 2, "{case}");

                tabs.runtime.pointer_up(at[0], at[1]);
                for _ in 0..60 {
                    tabs.runtime.frame(1.0 / 60.0);
                    let now = places(&tabs);
                    assert!(cover(&now, &held), "{case}: {held:?} then {now:?}");
                }
                let section = if onto == 'E' { Regular } else { from };
                let shown = tabs.section(section);
                assert!(shown.contains("ABC"), "{case}: {shown}");
                let split = crate::ui::split_tabs::group_key(tabs.id('A'));
                let slots = [tabs.rect(&split), tabs.rect(&tabs.key('C'))];
                assert!(cover(&boxes, &slots), "{case}: {boxes:?} {slots:?}");
            }
        }
    }
}

#[test]
fn a_split_that_stays_scattered_keeps_a_box_for_each_tab() {
    let mut tabs = split_between(TabSection::Favourite, |_| {});
    let browser = &mut tabs.runtime.state.browser;
    browser.split_view_limit = 3;
    let [a, b, f] =
        ['A', 'B', 'F'].map(|name| tabs.ids.iter().find(|(other, _)| *other == name).unwrap().1);
    browser.activate_tab(a);
    assert!(browser.add_split_pane(false));
    browser.place_split(f, 2);
    assert_eq!(browser.split_members(a), [a, b, f]);
    settle(&mut tabs.runtime);

    tabs.select("ABC");
    tabs.press('C');
    let at = tabs.hold_past('H');
    assert_eq!(tabs.boxes().len(), 3);
    tabs.release(at);
    assert!(tabs.section(TabSection::Favourite).contains("ABC"));
    assert_eq!(tabs.section(TabSection::Regular), "DEF");
    assert_eq!(tabs.runtime.state.browser.split_members(a), [a, b, f]);
}

#[test]
fn a_selection_dropped_on_a_favourite_or_a_pinned_tile_keeps_its_order() {
    let mut tabs = Tabs::new("", "FABCD", |state, id| {
        state
            .browser
            .move_tab_to(id('F'), TabSection::Favourite, 0)
            .unwrap();
        state.activate(id('D'));
    });
    tabs.select("ABC");
    let at = tabs.center(&format!("favourite-{}", tabs.id('F').raw()));
    tabs.press('B');
    tabs.drag_to(at);
    tabs.release(at);
    let favourites = tabs.section(TabSection::Favourite);
    assert!(
        favourites.contains("ABC") && favourites.len() == 4,
        "{favourites}"
    );
    assert_eq!(tabs.order(), ["", "D"]);

    let mut tabs = Tabs::new("PQR", "ABCDEF", |state, _| state.set_pinned_tabs_grid(true));
    tabs.select("BDF");
    let at = tabs.center(&tabs.key('Q'));
    tabs.press('D');
    tabs.drag_to(at);
    tabs.release(at);
    let [pinned, regular] = tabs.order();
    assert!(pinned.contains("BDF") && pinned.len() == 6, "{pinned}");
    assert_eq!(regular, "ACE");
}

#[test]
fn a_selection_drops_into_a_folder_whole() {
    let mut folder = None;
    let mut tabs = Tabs::new("", "ABCDEF", |state, id| {
        folder = state.browser.create_folder(&[id('D'), id('E')], "Work");
    });
    tabs.select("AB");
    tabs.press('A');
    tabs.drop_past('D');
    assert_eq!(tabs.order(), ["", "CDABEF"]);
    for name in ['A', 'B', 'D'] {
        let tab = tabs.runtime.state.browser.tab(tabs.id(name)).unwrap();
        assert!(folder.is_some() && tab.folder() == folder, "{name}");
    }
}

/// However the pointer gets there, a folder's row lights up and takes the drop where it shows.
#[test]
fn a_selection_drops_on_a_folder_row_where_it_shows() {
    let cases = [
        // Whether the folder starts closed, how far down its row the pointer rests, or on B's row,
        // the order after the drop, the folder's tabs and whether it is closed then.
        (true, None, "ABCDEF", "DE", true),
        (false, None, "ABCDEF", "DE", false),
        (true, Some(0.5), "ABCDEF", "ABCDE", false),
        (false, Some(0.5), "ABCDEF", "ABCDE", false),
        (true, Some(0.9), "DEABCF", "DE", true),
    ];
    for (closed, on_row, order, inside, closed_after) in cases {
        for steps in [1, 30] {
            let case = format!("closed {closed}, row {on_row:?}, {steps} steps");
            let mut folder = None;
            let mut tabs = Tabs::new("P", "ABCDEF", |state, id| {
                folder = state.browser.create_folder(&[id('D'), id('E')], "Work");
                state.browser.set_folder_collapsed(folder.unwrap(), closed);
            });
            tabs.runtime.poll = Some(crate::app::poll);
            let row = format!("folder-{}", folder.unwrap().raw());
            tabs.select("ABC");
            tabs.press('A');
            let [x, from] = tabs.center(&tabs.key('A'));
            let x = x + 30.0;
            let to = on_row.map_or(tabs.center(&tabs.key('B'))[1], |down| {
                let [_, y, _, h] = tabs.rect(&row);
                y + h * down
            });
            tabs.drag_to([x, from]);
            for step in 1..=steps {
                tabs.drag_to([x, from + (to - from) * step as f32 / steps as f32]);
            }
            if closed {
                let lit = folder.filter(|_| on_row == Some(0.5));
                assert_eq!(tabs.runtime.state.tab_drag.drop_header(), lit, "{case}");
            }

            tabs.hold([x, to]);
            let places = |tabs: &Tabs| [tabs.rect(&row)[1], tabs.center(&tabs.key('F'))[1]];
            let shown = places(&tabs);
            for _ in 0..30 {
                tabs.drag_to([x, to]);
                let now = places(&tabs);
                assert!(
                    now.iter()
                        .zip(&shown)
                        .all(|(now, was)| (now - was).abs() < 0.1),
                    "{case}: the rows moved from {shown:?} to {now:?} under a still pointer"
                );
            }

            tabs.release([x, to]);
            assert_eq!(tabs.order(), ["P", order], "{case}");
            let browser = &tabs.runtime.state.browser;
            let held: String = "ABCDEF"
                .chars()
                .filter(|name| browser.tab(tabs.id(*name)).unwrap().folder() == folder)
                .collect();
            assert_eq!(held, inside, "{case}");
            let folder = browser.folder(folder.unwrap()).unwrap();
            assert_eq!(folder.collapsed, closed_after, "{case}");
        }
    }
}

#[test]
fn the_strip_drags_a_selection_together() {
    let mut tabs = Tabs::new("P", "ABCD", |state, _| {
        state.set_tab_layout(TabLayout::Horizontal);
    });
    tabs.select("ABC");
    tabs.press('B');
    let at = tabs.hold_past('D');
    assert_eq!(tabs.shown("ABCD"), "DABC");
    tabs.release(at);
    assert_eq!(tabs.order(), ["P", "DABC"]);
}

#[test]
fn the_strip_takes_a_selection_up_to_the_window_edge() {
    let mut tabs = Tabs::new("P", "ABCD", |state, _| {
        state.set_tab_layout(TabLayout::Horizontal);
    });
    tabs.select("ABC");
    let blank = tabs.center("horizontal-window-drag");
    let outside = [980.0, blank[1]];

    tabs.press('B');
    tabs.hold(blank);
    assert_eq!(tabs.shown("ABCD"), "DABC");
    tabs.hold(outside);
    assert_eq!(tabs.shown("ABCD"), "ABCD");
    tabs.release(outside);
    assert_eq!(tabs.order(), ["P", "ABCD"]);
    assert!(tabs.selects("ABC"));

    tabs.press('B');
    tabs.hold(blank);
    tabs.release(blank);
    assert_eq!(tabs.order(), ["P", "DABC"]);
}

#[test]
fn a_selection_released_over_the_page_or_escaped_stays_put_and_drags_again() {
    let mut tabs = Tabs::new("P", "ABCD", |_, _| {});
    tabs.select("ABC");
    tabs.press('A');
    tabs.hold_past('P');
    tabs.hold(PAGE);
    assert_eq!(tabs.shown("ABCD"), "ABCD");
    tabs.release(PAGE);
    assert_eq!(tabs.order(), ["P", "ABCD"]);
    assert!(tabs.selects("ABC"));
    assert!(tabs.runtime.state.browser.displayed_split().is_none());

    tabs.press('B');
    let at = tabs.hold_past('P');
    tabs.runtime.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    tabs.release(at);
    assert_eq!(tabs.order(), ["P", "ABCD"]);
    assert!(tabs.selects("ABC"));

    tabs.press('C');
    tabs.drop_past('P');
    assert_eq!(tabs.order(), ["PABC", "D"]);
}

#[test]
fn a_selection_released_on_new_tab_after_a_valid_target_stays_put() {
    let mut tabs = Tabs::new("PQ", "ABCD", |_, _| {});
    tabs.select("AC");
    tabs.press('C');
    tabs.hold_past('D');
    assert_eq!(tabs.shown("ABCD"), "BDAC");

    let at = tabs.center("new-tab");
    tabs.hold(at);
    assert_eq!(tabs.shown("ABCD"), "ABCD");

    tabs.release(at);
    assert_eq!(tabs.order(), ["PQ", "ABCD"]);
    assert!(tabs.selects("AC"));
}

#[test]
fn a_selection_released_on_new_tab_under_the_list_stays_put() {
    let mut tabs = Tabs::new("PQ", "ABCD", |state, _| {
        state.settings.new_tab_position = NewTabPosition::Bottom;
    });
    tabs.select("AC");
    tabs.press('C');
    tabs.hold_past('D');
    assert_eq!(tabs.shown("ABCD"), "BDAC");
    let at = tabs.center("new-tab");
    tabs.hold(at);
    assert_eq!(tabs.shown("ABCD"), "ABCD");
    tabs.release(at);
    assert_eq!(tabs.order(), ["PQ", "ABCD"]);
    assert!(tabs.selects("AC"));

    let [x, y, w, h] = tabs.rect("new-tab");
    let blank = [x + w / 2.0, y + h * 3.0];
    tabs.press('C');
    tabs.hold(blank);
    tabs.release(blank);
    assert_eq!(tabs.order(), ["PQ", "BDAC"]);

    tabs.select("");
    let at = tabs.center("new-tab");
    tabs.press('B');
    tabs.hold(at);
    tabs.release(at);
    assert_eq!(tabs.order(), ["PQ", "DACB"]);
}

/// Without a target the list loses the room it opened, so the button leaves the still pointer.
#[test]
fn a_selection_stays_off_new_tab_as_the_list_shrinks_under_it() {
    let mut tabs = Tabs::new("PQR", "ABCD", |state, _| {
        state.set_pinned_tabs_grid(true);
        state.settings.new_tab_position = NewTabPosition::Bottom;
    });
    tabs.select("PQ");
    tabs.press('P');
    tabs.hold_past('D');
    let open = tabs.rect("new-tab");
    let at = tabs.center("new-tab");
    tabs.drag_to(at);
    for _ in 0..60 {
        tabs.drag_to(at);
        assert!(tabs.boxes().is_empty());
    }
    assert!(tabs.rect("new-tab")[1] < open[1]);
    tabs.release(at);
    assert_eq!(tabs.order(), ["PQR", "ABCD"]);
}

#[test]
fn a_selected_tab_hidden_in_a_closed_folder_stays_there() {
    let mut folder = None;
    let mut tabs = Tabs::new("P", "ABCDEF", |state, id| {
        folder = state.browser.create_folder(&[id('D'), id('E')], "Work");
        state.browser.set_folder_collapsed(folder.unwrap(), true);
    });
    tabs.select("ABD");
    tabs.press('B');
    tabs.drop_past('P');
    assert_eq!(tabs.order(), ["PAB", "CDEF"]);
    let hidden = tabs.runtime.state.browser.tab(tabs.id('D')).unwrap();
    assert_eq!(hidden.folder(), folder);
}

#[test]
fn a_click_or_a_drag_outside_the_selection_concerns_one_tab() {
    let mut tabs = Tabs::new("P", "ABCD", |_, _| {});
    tabs.select("ABC");
    tabs.press('D');
    let at = tabs.hold_past('P');
    assert!(tabs.runtime.state.tab_drag.selection().is_empty());
    tabs.release(at);
    assert_eq!(tabs.order(), ["PD", "ABC"]);

    tabs.select("ABC");
    tabs.click('B', Mods::default());
    assert!(tabs.selects(""));
    let active = tabs.runtime.state.browser.active_tab().map(Tab::id);
    assert_eq!(active, Some(tabs.id('B')));
    assert_eq!(tabs.order(), ["PD", "ABC"]);
}
