// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::FakeEngine;
use elaris::engine_api::MouseKind;
use elaris_ui::{Key, KeyEvent, Mods, WheelEvent};

fn window(scale: f32) -> (Runtime<AppState>, FakeEngine, TabId) {
    let mut state = AppState::new(Some("example.com"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    tools(&mut state, id).receive(9, Event::Reset);
    let mut ui = Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 820.0),
        Env::new(true, scale),
    );
    ui.set_system_reduced_motion(true);
    ui.poll = Some(crate::app::poll);
    settle(&mut ui);
    fake.commands.try_iter().for_each(drop);
    click(&mut ui, "devtools-responsive");
    settle(&mut ui);
    (ui, fake, id)
}

fn settle(ui: &mut Runtime<AppState>) {
    for _ in 0..5 {
        ui.frame(0.016);
    }
}

fn choose(ui: &mut Runtime<AppState>, menu: &str, item: usize) {
    click(ui, &format!("responsive-{menu}-trigger"));
    settle(ui);
    click(ui, &format!("responsive-{menu}-item{item}"));
    settle(ui);
}

fn resizes(fake: &FakeEngine, id: TabId) -> Vec<(i32, i32, f64)> {
    fake.commands
        .try_iter()
        .filter_map(|command| match command {
            Request::View(
                tab,
                ViewCommand::Resize {
                    width,
                    height,
                    scale,
                },
            ) if tab == id => Some((width, height, scale)),
            _ => None,
        })
        .collect()
}

#[test]
fn closing_devtools_dismisses_its_menu_before_a_late_release() {
    for (trigger, item) in [
        ("devtools-more", "devtools-panels-item3"),
        ("responsive-devices-trigger", "responsive-devices-item3"),
        ("responsive-zoom-trigger", "responsive-zoom-item2"),
    ] {
        let (mut ui, _fake, id) = window(1.0);
        ui.update(|s, _| tools(s, id).width = 304.0);
        settle(&mut ui);
        click(&mut ui, trigger);
        settle(&mut ui);
        let (x, y) = press(&mut ui, item);
        assert!(ui.state.open_dropdown.is_some(), "{trigger}");
        ui.update(|s, tx| {
            crate::shortcuts::dispatch(s, elaris_commands::Shortcut::ToggleDevTools, tx)
        });
        assert!(ui.state.browser.devtools_mut(id).is_none());
        assert_eq!(ui.state.open_dropdown, None, "{trigger}");
        ui.state.open_keyed_dropdown("toolbar-menu");
        ui.pointer_up(x, y);
        ui.frame(0.016);
        assert_eq!(ui.state.open_dropdown, Some("toolbar-menu"), "{trigger}");
    }
}

#[test]
fn closing_devtools_leaves_an_unrelated_menu_open() {
    let (mut ui, _fake, id) = window(1.0);
    ui.state.open_keyed_dropdown("toolbar-menu");
    toggle(&mut ui.state, id);
    assert_eq!(ui.state.open_dropdown, Some("toolbar-menu"));
}

#[test]
fn responsive_sizes_ladybird_not_the_window_and_restores_the_page_on_close() {
    let (mut ui, fake, id) = window(2.0);
    assert_eq!(resizes(&fake, id), [(800, 1600, 2.0)]);
    let [x, y, w, h] = ui.presented("responsive-frame").unwrap().0;
    let [left, top, width, height] = ui.presented("responsive-stage").unwrap().0;
    assert!(w < 400.0 && (h - 2.0 * w).abs() < 1.0);
    assert!((x + w / 2.0 - left - width / 2.0).abs() <= 1.0);
    assert!(y >= top && y + h < top + height);
    ui.set_viewport((1120.0, 640.0), 2.0);
    settle(&mut ui);
    assert!(ui.presented("responsive-frame").unwrap().0[2] < w);
    assert!(resizes(&fake, id).is_empty());
    click(&mut ui, "responsive-rotate");
    settle(&mut ui);
    assert_eq!(resizes(&fake, id), [(1600, 800, 2.0)]);
    fake.updates
        .send(Update::DevTools(id, 10, Box::new(Event::Reset)))
        .unwrap();
    settle(&mut ui);
    assert_eq!(inspector(&ui.state, id).responsive.size, [800, 400]);
    assert!(ui.presented("responsive-frame").is_some());
    click(&mut ui, "devtools-close");
    settle(&mut ui);
    let [_, _, w, h] = ui.presented("page-layout").unwrap().0;
    assert!(ui.presented("responsive-frame").is_none());
    assert_eq!(
        resizes(&fake, id).last(),
        Some(&((w * 2.0) as i32, (h * 2.0) as i32, 2.0))
    );
}

#[test]
fn presets_and_zoom_keep_mouse_wheel_and_picker_in_page_coordinates() {
    let (mut ui, fake, id) = window(1.25);
    choose(&mut ui, "devices", 3);
    assert_eq!(resizes(&fake, id).last(), Some(&(430, 932, 1.0)));
    choose(&mut ui, "zoom", 2);
    let [x, y, w, h] = ui.presented("responsive-frame").unwrap().0;
    assert_eq!([w, h], [215.0, 466.0]);
    assert!(resizes(&fake, id).is_empty());
    let (px, py) = (x + 66.0, y + 100.0);
    ui.pointer_move(px, py);
    ui.pointer_down(px, py);
    ui.pointer_up(px, py);
    ui.wheel_event(WheelEvent::new(0.0, 12.0).at(px, py));
    settle(&mut ui);
    let mut kinds = Vec::new();
    for cmd in fake.commands.try_iter() {
        if let Request::View(tab, ViewCommand::Mouse(event)) = cmd
            && tab == id
            && matches!(event.kind, MouseKind::Down | MouseKind::Wheel)
        {
            assert_eq!((event.x, event.y), (132, 200));
            kinds.push(event.kind);
        }
    }
    assert_eq!(kinds, [MouseKind::Down, MouseKind::Wheel]);
    click(&mut ui, "devtools-pick");
    settle(&mut ui);
    assert!(inspector(&ui.state, id).picking);
    assert_eq!(ui.presented("responsive-frame").unwrap().0, [x, y, w, h]);
    ui.pointer_move(px, py);
    ui.pointer_down(px, py);
    ui.pointer_up(px, py);
    settle(&mut ui);
    let events: Vec<_> = fake
        .commands
        .try_iter()
        .filter_map(|cmd| match cmd {
            Request::View(tab, ViewCommand::DevTools(9, event)) if tab == id => Some(event),
            _ => None,
        })
        .collect();
    assert!(
        events.contains(&Command::Hover { x: 132, y: 200 }),
        "{events:?}"
    );
    assert!(
        events.contains(&Command::Pick { x: 132, y: 200 }),
        "{events:?}"
    );
}

#[test]
fn editing_and_dragging_use_css_pixels_and_escape_restores_the_original() {
    let (mut ui, fake, id) = window(1.0);
    let key = |ui: &mut Runtime<AppState>, key, mods| {
        ui.key(KeyEvent { key, mods });
        ui.frame(0.016);
    };
    click(&mut ui, "responsive-width");
    key(
        &mut ui,
        Key::Command('a'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    key(&mut ui, Key::Text("360".into()), Mods::default());
    key(&mut ui, Key::Enter, Mods::default());
    key(
        &mut ui,
        Key::Up,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    settle(&mut ui);
    assert_eq!(inspector(&ui.state, id).responsive.size, [370, 800]);
    key(&mut ui, Key::Text("99".into()), Mods::default());
    assert_eq!(inspector(&ui.state, id).responsive.fields[0].text, "99");
    key(&mut ui, Key::Escape, Mods::default());
    settle(&mut ui);
    assert_eq!(inspector(&ui.state, id).responsive.fields[0].text, "370");
    let [_, _, w, _] = ui.presented("responsive-frame").unwrap().0;
    let (x, y) = ui.find("responsive-grip-corner").unwrap();
    ui.pointer_down(x, y);
    ui.pointer_move(x - 10.0 * w / 370.0, y - 40.0 * w / 370.0);
    settle(&mut ui);
    assert_eq!(inspector(&ui.state, id).responsive.size, [350, 760]);
    key(&mut ui, Key::Escape, Mods::default());
    settle(&mut ui);
    assert_eq!(inspector(&ui.state, id).responsive.size, [370, 800]);
    assert_eq!(resizes(&fake, id).last(), Some(&(370, 800, 1.0)));
    click(&mut ui, "responsive-capture");
    assert!(fake.commands.try_iter().any(|cmd| {
        matches!(cmd, Request::View(tab, ViewCommand::Screenshot { full: false }) if tab == id)
    }));
}

#[test]
fn size_edits_are_bounded_and_invalid_input_reverts_without_a_resize() {
    let (mut ui, fake, id) = window(1.0);
    resizes(&fake, id);
    let edit = |ui: &mut Runtime<AppState>, value: &str| {
        click(ui, "responsive-width");
        ui.update(|s, _| tools(s, id).responsive.fields[0].replace_text(value));
        click(ui, "responsive-height");
        settle(ui);
    };
    edit(&mut ui, "abc");
    assert_eq!(inspector(&ui.state, id).responsive.fields[0].text, "400");
    assert!(resizes(&fake, id).is_empty());
    edit(&mut ui, "99999");
    assert_eq!(resizes(&fake, id), [(2048, 800, 1.0)]);
    edit(&mut ui, "0");
    assert_eq!(resizes(&fake, id), [(100, 800, 1.0)]);
}

#[test]
fn changing_density_respects_site_zoom_and_only_affects_the_inspected_tab() {
    let (mut ui, fake, id) = window(2.0);
    resizes(&fake, id);
    ui.update(|s, _| {
        let profile = s.browser.active_tab().unwrap().profile();
        s.browser
            .set_zoom_preferences(profile, 125, &Default::default());
    });
    settle(&mut ui);
    assert_eq!(resizes(&fake, id), [(800, 1600, 1.6)]);
    choose(&mut ui, "zoom", 10);
    assert_eq!(resizes(&fake, id), [(400, 800, 0.8)]);
    assert_eq!(
        ui.state
            .browser
            .page_zoom(ui.state.browser.active_tab().unwrap()),
        125
    );
    ui.update(|s, _| {
        let other = s.browser.open_tab("example.org").unwrap();
        s.browser.activate_tab(other);
    });
    settle(&mut ui);
    let other = ui.state.browser.active_tab().unwrap().id();
    assert_ne!(other, id);
    assert!(ui.presented("responsive-toolbar").is_none());
    let [_, _, w, h] = ui.presented("page-layout").unwrap().0;
    assert_eq!(
        resizes(&fake, other).last(),
        Some(&((w * 2.0) as i32, (h * 2.0) as i32, 2.0))
    );
    ui.update(|s, _| s.browser.activate_tab(id));
    settle(&mut ui);
    assert!(ui.presented("responsive-toolbar").is_some());
    click(&mut ui, "devtools-responsive");
    settle(&mut ui);
    assert!(ui.presented("responsive-toolbar").is_none());
    assert!(ui.presented("devtools").is_some());
    let [_, _, w, h] = ui.presented("page-layout").unwrap().0;
    assert_eq!(
        resizes(&fake, id).last(),
        Some(&((w * 2.0) as i32, (h * 2.0) as i32, 2.0))
    );
}

#[test]
fn automatic_density_tracks_the_display_but_preview_zoom_does_not_resize_the_page() {
    let (mut ui, fake, id) = window(1.0);
    assert_eq!(resizes(&fake, id), [(400, 800, 1.0)]);
    choose(&mut ui, "zoom", 5);
    ui.set_viewport((1280., 820.), 2.0);
    settle(&mut ui);
    assert_eq!(resizes(&fake, id), [(800, 1600, 2.0)]);
    let [_, _, w, h] = ui.presented("responsive-frame").unwrap().0;
    assert_eq!([w, h], [500., 1000.]);
    choose(&mut ui, "devices", 8);
    assert!(fake.commands.try_iter().any(|cmd| {
        matches!(cmd, Request::View(tab, ViewCommand::Screenshot { full: true }) if tab == id)
    }));
}

#[test]
fn ui_scale_keeps_the_automatic_pixel_ratio_at_a_fractional_display_boundary() {
    let (mut ui, fake, id) = window(1.5);
    assert_eq!(resizes(&fake, id), [(800, 1600, 2.0)]);
    // Dividing the effective scale by 0.9 would round 1.5 down and select 1x.
    ui.update(|state, _| state.set_ui_scale(90));
    settle(&mut ui);
    assert_eq!(ui.state.browser.display_scale(), 1.5);
    assert_eq!(ui.state.browser.scale(), ui.input_scale());
    assert!(resizes(&fake, id).is_empty());
}

#[test]
fn the_default_window_keeps_room_for_the_preview_beside_the_sidebar() {
    let (mut ui, _fake, _) = window(1.0);
    ui.set_viewport(crate::ui::theme::WINDOW_SIZE, 1.0);
    settle(&mut ui);
    let [left, top, width, _] = ui.presented("responsive-stage").unwrap().0;
    assert!(width >= 310.);
    for control in [
        "devices-trigger",
        "width",
        "height",
        "zoom-trigger",
        "rotate",
        "capture",
    ] {
        let [x, y, w, h] = ui.presented(&format!("responsive-{control}")).unwrap().0;
        assert!(
            x >= left && x + w <= left + width && y + h <= top,
            "{control}"
        );
    }
}

#[test]
fn only_the_inspected_split_pane_uses_the_override() {
    use crate::browser::split::Split;
    let (mut ui, fake, id) = window(1.0);
    resizes(&fake, id);
    ui.update(|s, _| {
        let other = s.browser.open_tab("example.org").unwrap();
        s.browser.split = Split::of(&[id, other], 0.5);
    });
    settle(&mut ui);
    let split = ui.state.browser.displayed_split().unwrap();
    let other = split.panes()[1].unwrap();
    let [_, _, w, h] = split.pane_rect(ui.presented("page-layout").unwrap().0, 1);
    assert_eq!(
        resizes(&fake, other).last(),
        Some(&(w.round() as i32, h.round() as i32, 1.0))
    );
    click(&mut ui, "responsive-rotate");
    settle(&mut ui);
    assert_eq!(resizes(&fake, id), [(800, 400, 1.0)]);
    ui.update(|s, _| s.browser.activate_tab(other));
    settle(&mut ui);
    assert!(ui.presented("responsive-frame").is_none());
    let [_, _, w, h] = split.pane_rect(ui.presented("page-layout").unwrap().0, 0);
    assert_eq!(
        resizes(&fake, id).last(),
        Some(&(w.round() as i32, h.round() as i32, 1.0))
    );
}

#[test]
fn a_resize_refreshes_the_selected_element_once_after_dragging() {
    let (mut ui, fake, id) = window(2.0);
    fake.updates
        .send(Update::DevTools(id, 9, Box::new(tree())))
        .unwrap();
    settle(&mut ui);
    let inspections = || {
        fake.commands.try_iter().filter(|cmd| {
            matches!(cmd, Request::View(tab, ViewCommand::DevTools(9, Command::Inspect { node: 5 })) if *tab == id)
        }).count()
    };
    assert_eq!(inspections(), 1);
    let (x, y) = ui.find("responsive-grip-width").unwrap();
    ui.pointer_down(x, y);
    for dx in [5., 10., 15., 20.] {
        ui.pointer_move(x + dx, y);
        settle(&mut ui);
    }
    assert_eq!(inspections(), 0);
    ui.pointer_up(x + 20., y);
    settle(&mut ui);
    assert_eq!(inspections(), 1);
}

#[test]
fn fullscreen_temporarily_restores_the_whole_screen_and_exits_to_responsive() {
    use crate::engine::TabUpdate;
    let (mut ui, fake, id) = window(1.0);
    resizes(&fake, id);
    fake.updates
        .send(Update::Tab(id, TabUpdate::WebFullscreen(true)))
        .unwrap();
    ui.set_full_screen(true);
    ui.set_viewport((1600., 900.), 1.);
    settle(&mut ui);
    assert!(ui.presented("responsive-frame").is_none());
    assert!(ui.presented("devtools").is_none());
    assert_eq!(resizes(&fake, id).last(), Some(&(1600, 900, 1.0)));
    fake.updates
        .send(Update::Tab(id, TabUpdate::WebFullscreen(false)))
        .unwrap();
    ui.set_full_screen(false);
    ui.set_viewport((1280., 820.), 1.);
    settle(&mut ui);
    assert!(ui.presented("responsive-frame").is_some());
    assert_eq!(resizes(&fake, id).last(), Some(&(400, 800, 1.0)));
}

#[test]
fn a_scrolled_preview_anchors_highlights_and_form_suggestions_to_the_page() {
    let (mut ui, fake, id) = window(2.0);
    ui.update(|s, tx| {
        let r = &mut tools(s, id).responsive;
        r.zoom = Some(150);
        r.density = Some(1);
        tx.focus(viewport::page_focus_key(&s.browser), false);
    });
    settle(&mut ui);
    let [left, top, w, h] = ui.presented("responsive-frame").unwrap().0;
    assert_eq!([w, h], [600., 1200.]);
    ui.update(|_, tx| tx.scroll_to_instant("responsive-stage", 20., 80.));
    settle(&mut ui);
    let [x, y, ..] = ui.presented("responsive-frame").unwrap().0;
    assert_eq!([x, y], [left - 20., top - 80.]);
    let event = serde_json::from_str(
        r#"{"kind":"hover","node":5,"value":{"x":40,"y":100,"width":200,"height":36,"top":true}}"#,
    )
    .unwrap();
    fake.updates
        .send(Update::DevTools(id, 9, Box::new(event)))
        .unwrap();
    let picker = serde_json::from_str(
        r#"{"kind":"datalist","x":40,"y":100,"minimum_width":200,"height":36,
        "rows":[{"id":1,"value":"DE","label":"Germany","highlighted":true}]}"#,
    )
    .unwrap();
    fake.updates
        .send(Update::FormPicker(id, Some((1, picker))))
        .unwrap();
    settle(&mut ui);
    for key in ["devtools-highlight", "page-datalist-input"] {
        let rect = ui
            .presented(key)
            .unwrap_or_else(|| panic!("missing {key}"))
            .0;
        assert_eq!(rect, [x + 60., y + 150., 300., 54.], "{key}");
    }
}

#[test]
fn accessibility_bounds_follow_preview_zoom_and_fit_at_either_density() {
    use crate::engine::TabUpdate;
    use elaris::engine_api::{AccessibilityEvent, AccessibilityNode};

    let (mut ui, fake, id) = window(2.0);
    ui.update(|s, _| s.browser.set_accessibility(true));
    for (zoom, density) in [(Some(50), None), (Some(100), Some(1)), (None, Some(2))] {
        ui.update(|s, _| {
            let r = &mut tools(s, id).responsive;
            r.zoom = zoom;
            r.density = density;
        });
        settle(&mut ui);
        let event = AccessibilityEvent::Tree {
            seq: 1,
            nodes: vec![AccessibilityNode {
                id: 1,
                role: "button".into(),
                bounds: [100, 100, 100, 40],
                ..Default::default()
            }],
        };
        fake.updates
            .send(Update::Tab(id, TabUpdate::Accessibility(event)))
            .unwrap();
        ui.state.browser.poll();
        let changes = ui.state.browser.take_accessibility_changes();
        let page = &changes.updates[0];
        let tree = ui.accessibility_tree();
        let (_, host) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.tree_id() == Some(page.tree_id))
            .unwrap();
        let transform = host.transform().unwrap();
        let button = transform.transform_rect_bbox(page.nodes[0].1.bounds().unwrap());
        let frame = transform.transform_rect_bbox(host.bounds().unwrap());
        let [x, y, width, height] = ui.presented("responsive-frame").unwrap().0.map(f64::from);
        let scale = width / 400.0;
        for (actual, expected) in [
            (frame.width(), width),
            (frame.height(), height),
            (button.x0, x + 100.0 * scale),
            (button.y0, y + 100.0 * scale),
            (button.width(), 100.0 * scale),
            (button.height(), 40.0 * scale),
        ] {
            assert!(
                (actual - expected).abs() < 0.5,
                "{actual} vs {expected} at {zoom:?}"
            );
        }
    }
}

#[cfg(feature = "ladybird-bridge")]
#[test]
#[ignore = "requires a built Ladybird bridge, helpers and resources"]
fn live_responsive_viewport_reflows_the_same_document() {
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("responsive.html");
    std::fs::write(&file, r#"<!doctype html><style>
        body { margin: 0; color: red; height: 1200px; }
        @media (max-width: 500px) { body { color: blue; } }
        </style><body><script>
        const start = performance.timeOrigin;
        function measure() {
            document.title = [start, innerWidth, innerHeight, devicePixelRatio,
                matchMedia('(max-width: 500px)').matches, getComputedStyle(document.body).color].join(':')
        }
        window.addEventListener('resize', measure);
        measure();
        </script>"#).unwrap();
    let mut browser = crate::browser::Browser::default();
    let downloads = dir.path().join("downloads");
    std::fs::create_dir(&downloads).unwrap();
    browser.connect(
        Engine::start(|_| {}, dir.path().join("profile"), Some(downloads.clone())).unwrap(),
    );
    browser.note_scale(1.0, 1.0);
    browser.note_dark(false);
    browser.set_viewport([960.0, 640.0]);
    let id = browser.open_tab(file.to_str().unwrap()).unwrap();
    let measure = |browser: &mut crate::browser::Browser, expected: &str| {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            browser.poll();
            let tab = browser.tab(id).unwrap();
            if let Some((start, dimensions)) = tab.title.split_once(':')
                && dimensions == expected
                && tab.surface.frames() > 0
            {
                break start.to_owned();
            }
            assert!(
                Instant::now() < deadline,
                "Expected {expected}, got {:?}, {:?}",
                tab.title,
                tab.error
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let document = measure(&mut browser, "960:640:1:false:rgb(255, 0, 0)");
    browser.toggle_devtools(id, false);
    let r = &mut browser.devtools_mut(id).unwrap().responsive;
    r.enabled = true;
    r.density = Some(2);
    assert_eq!(
        measure(&mut browser, "400:800:2:true:rgb(0, 0, 255)"),
        document
    );
    for (full, height) in [(false, 1600), (true, 2400)] {
        browser.take_screenshot(id, full);
        let deadline = Instant::now() + Duration::from_secs(15);
        while browser.poll().screenshots.is_empty() {
            assert!(Instant::now() < deadline, "Timed out saving screenshot");
            std::thread::sleep(Duration::from_millis(10));
        }
        let saved = browser.downloads();
        let path = saved.last().unwrap().destination.as_ref().unwrap();
        assert!(path.starts_with(&downloads));
        let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
        let image = png::Decoder::new(file).read_info().unwrap();
        assert_eq!(image.info().size(), (800, height));
    }
    browser.devtools_mut(id).unwrap().responsive.rotate();
    assert_eq!(
        measure(&mut browser, "800:400:2:false:rgb(255, 0, 0)"),
        document
    );
    let profile = browser.active_tab().unwrap().profile();
    browser.set_zoom_preferences(profile, 125, &Default::default());
    let r = &mut browser.devtools_mut(id).unwrap().responsive;
    r.density = Some(1);
    r.set_size([360, 720]);
    assert_eq!(
        measure(&mut browser, "360:720:1:true:rgb(0, 0, 255)"),
        document
    );
    browser.toggle_devtools(id, false);
    assert_eq!(
        measure(&mut browser, "768:512:1.25:false:rgb(255, 0, 0)"),
        document
    );
    browser.set_zoom_preferences(profile, 100, &Default::default());
    assert_eq!(
        measure(&mut browser, "960:640:1:false:rgb(255, 0, 0)"),
        document
    );
    browser.shut_down();
}
