// SPDX-License-Identifier: GPL-3.0-only

use elaris::ladybird::{
    AuthenticationCredentials, Event, FormPicker, Key, KeyEvent, Ladybird, LinkClick, MouseEvent,
    MouseKind, StartupOptions, WebView, WheelPhase,
};
use elaris_core::context::{ContextKey, ProfileId};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

fn respond(mut stream: TcpStream) {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut lines = BufReader::new(&stream).lines().map_while(Result::ok);
    let Some(request) = lines.next() else { return };
    let headers: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
    let authenticated = headers
        .iter()
        .any(|line| line.eq_ignore_ascii_case("Authorization: Basic dGVzdDp0ZXN0"));
    let path = request.split_whitespace().nth(1);
    let mut gpc_headers = headers.iter().filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("Sec-GPC").then(|| value.trim())
    });
    let gpc = match (gpc_headers.next(), gpc_headers.next()) {
        (None, _) => "absent",
        (Some("1"), None) => "1",
        _ => "invalid",
    };
    let page;
    let (status, extra, body) = match path {
        Some("/gpc") => {
            page = format!(
                r#"<!doctype html><script>
                const worker = new Worker('/worker.js');
                worker.onmessage = async event => {{
                    const page = await (await fetch('/echo')).text();
                    document.title = [location.hash, navigator.globalPrivacyControl, '{gpc}', page, event.data].join(':');
                    worker.terminate();
                }};
            </script>"#
            );
            ("200 OK", "", page.as_str())
        }
        Some("/worker.js") => (
            "200 OK",
            "",
            "fetch('/echo').then(r => r.text()).then(value => postMessage(value))",
        ),
        Some("/echo") => ("200 OK", "", gpc),
        Some("/form") if !authenticated => (
            "401 Unauthorized",
            "WWW-Authenticate: Basic realm=\"fixture\"\r\n",
            "",
        ),
        Some("/form") => (
            "200 OK",
            "Set-Cookie: session=1; Path=/\r\nSet-Cookie: persistent=1; Path=/; Max-Age=3600\r\n",
            r#"<!doctype html><input list="cities" oninput="document.title=this.value">
            <datalist id="cities"><option value="London"><option value="Oslo"></datalist>
            <script>document.querySelector('input').focus(); document.title="ready"</script>"#,
        ),
        Some("/picker") => (
            "200 OK",
            "",
            r#"<!doctype html><section id="promotion" class="ad promo"><div id="repeat" style="height:100px;background:lime">Sponsor</div></section><aside id="repeat"></aside>
            <section class="promo">Similar</section><section class="AD">Other case</section><p style="height:2000px">Tall</p>
            <script>onkeydown = event => {
                if (event.key === "s") return scrollBy(0, 30);
                promotion.className = "promo ad";
                document.querySelector("p").insertAdjacentHTML("beforebegin", '<section class="promo">Late</section>');
            };
            onscroll = () => document.title = "scrolled";
            document.title = "picker"</script>"#,
        ),
        // In quirks mode, `a.promo` hides both the HTML link and the first SVG one.
        Some("/quirks") => (
            "200 OK",
            "",
            r#"<a class="promo wide" style="display:block;height:40px">Ad</a>
            <svg width="90" height="30"><a class="PROMO"><rect width="20" height="20"/></a><a class="wide"><rect x="40" width="20" height="20"/></a></svg>
            <script>document.title = document.compatMode</script>"#,
        ),
        // Rules match local names, and only HTML ones in any case. The title has how many each matches.
        Some("/tags") => (
            "200 OK",
            "",
            r#"<style>body > * { display: block; height: 40px }</style>
            <a class="promo wide">Ad</a><foreignobject class="slot">Ad</foreignobject><foreignobject class="slot">Ad</foreignobject>
            <svg><foreignObject class="slot" width="90" height="30"><p>Ad</p></foreignObject></svg>
            <script>const link = document.createElementNS("http://www.w3.org/2000/svg", "svg:a")
            link.setAttribute("class", "PROMO")
            document.querySelector("svg").append(link)
            document.title = ["a.promo", "foreignobject.slot", "foreignObject.slot"].map(rule => document.querySelectorAll(rule).length)</script>"#,
        ),
        Some("/selection") => (
            "200 OK",
            "",
            r#"<!doctype html><a href="/target">before brown after</a>
            <script>
            const link = document.querySelector("a");
            link.focus();
            let first = true;
            link.oncontextmenu = () => {
                if (first) {
                    getSelection().setBaseAndExtent(link.firstChild, 9, link.firstChild, 12);
                    first = false;
                } else {
                    link.textContent = "x".repeat(301);
                    getSelection().selectAllChildren(link);
                }
            };
            document.title = "selection:" + location.hash;
            </script>"#,
        ),
        Some("/cookies") => (
            "200 OK",
            "",
            r#"<script>document.title = "cookies:" + document.cookie.split("; ").sort().join(",")</script>"#,
        ),
        _ => ("404 Not Found", "", ""),
    };
    let mime = if path == Some("/worker.js") {
        "text/javascript"
    } else {
        "text/html"
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\n{extra}Content-Type: {mime}\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

#[track_caller]
fn wait_for<T>(
    app: &mut Ladybird,
    events: &Receiver<Event>,
    mut take: impl FnMut(Event) -> Option<T>,
) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(value) = events.try_iter().find_map(&mut take) {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "expected page event did not arrive"
        );
        app.wait(Some(Duration::from_millis(20))).unwrap();
    }
}

#[test]
fn authentication_datalist_session_cookies_and_global_privacy_control() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(|| respond(stream));
        }
    });
    let profile = tempfile::tempdir().unwrap();
    let resources =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor/ladybird/Base/res");
    let start = |restore_session_cookies, global_privacy_control| {
        let (sender, events) = channel();
        let mut app = Ladybird::new_with_options(
            Some(&resources),
            profile.path(),
            StartupOptions {
                restore_session_cookies,
                global_privacy_control,
            },
            move |_, event| {
                let _ = sender.send(event);
            },
        )
        .unwrap();
        app.watch_extension_bindings();
        let bindings = wait_for(&mut app, &events, |event| match event {
            Event::ExtensionBindings(bindings) => Some(bindings),
            _ => None,
        });
        assert!(bindings.normal.is_empty() && bindings.private.is_empty());
        assert!(bindings.new_tab.is_none());
        let mut view = app.create_view(1, 60.0).unwrap();
        view.resize(800, 600, 1.0).unwrap();
        view.set_focus(true).unwrap();
        (app, view, events)
    };
    {
        let (mut app, mut view, events) = start(false, false);
        view.load(&format!("{origin}/form")).unwrap();
        let challenge = wait_for(&mut app, &events, |event| match event {
            Event::Authentication(request) => request,
            _ => None,
        });
        assert_eq!(challenge.origin, origin);
        view.reply_to_authentication(
            challenge.request_id,
            Some(&AuthenticationCredentials {
                username: "test".into(),
                password: "test".into(),
            }),
        )
        .unwrap();
        wait_for(&mut app, &events, |event| {
            matches!(event, Event::Title(s) if s == "ready").then_some(())
        });
        for pressed in [true, false] {
            view.key_event(KeyEvent {
                key: Key::Character('n'),
                pressed,
                modifiers: 0,
                repeat: false,
            })
            .unwrap();
        }
        let (request, option) = wait_for(&mut app, &events, |event| match event {
            Event::FormPicker(Some((request, FormPicker::Datalist { rows, .. })))
                if rows.len() == 1 && rows[0].value == "London" =>
            {
                Some((request, rows[0].id))
            }
            _ => None,
        });
        view.reply_to_picker(request, Some(option.to_string().as_bytes()))
            .unwrap();
        wait_for(&mut app, &events, |event| {
            matches!(event, Event::Title(s) if s == "London").then_some(())
        });
        view.load(&format!("{origin}/cookies")).unwrap();
        let title = wait_for(&mut app, &events, |event| match event {
            Event::Title(s) if s.starts_with("cookies:") => Some(s),
            _ => None,
        });
        assert_eq!(title, "cookies:persistent=1,session=1");
        view.load(&format!(
            "{origin}/selection#part:~:text=old&custom=value&text=other&mode=one%26two"
        ))
        .unwrap();
        let title = wait_for(&mut app, &events, |event| match event {
            Event::Title(s) if s.starts_with("selection:") => Some(s),
            _ => None,
        });
        assert_eq!(title, "selection:#part");
        // A partial word expands to a match with context. A single 301-character word
        // cannot form a range directive and must not reuse the preceding menu's link.
        for (selection, highlight_url) in [
            (
                "own".to_owned(),
                Some(format!(
                    "{origin}/selection#part:~:custom=value&mode=one%26two&text=before-,brown"
                )),
            ),
            ("x".repeat(301), None),
        ] {
            for pressed in [true, false] {
                view.key_event(KeyEvent {
                    key: Key::ContextMenu,
                    pressed,
                    modifiers: 0,
                    repeat: false,
                })
                .unwrap();
            }
            let menu = wait_for(&mut app, &events, |event| match event {
                Event::ContextMenu(menu) => Some(menu),
                _ => None,
            });
            assert_eq!(menu.url, format!("{origin}/target"));
            assert_eq!(menu.selection, selection);
            assert!(menu.has_highlight_range);
            assert_eq!(menu.highlight_url, highlight_url);
        }
        view.load(&format!("{origin}/picker")).unwrap();
        let title_is = |expected: &str, app: &mut Ladybird| {
            wait_for(app, &events, |event| {
                matches!(event, Event::Title(s) if s == expected).then_some(())
            });
        };
        title_is("picker", &mut app);
        view.preview_element(41, Some([20, 16]), None, 0).unwrap();
        let rect = wait_for(&mut app, &events, |event| match event {
            Event::ElementOverlay(41, json) => Some(json),
            _ => None,
        });
        let rect: serde_json::Value = serde_json::from_str(&rect).unwrap();
        assert_eq!(rect[0]["height"].as_f64(), Some(100.0));
        assert!(rect[0].get("name").is_none());
        let press = |character, view: &mut WebView| {
            for pressed in [true, false] {
                view.key_event(KeyEvent {
                    key: Key::Character(character),
                    pressed,
                    modifiers: 0,
                    repeat: false,
                })
                .unwrap();
            }
        };
        press('s', &mut view);
        title_is("scrolled", &mut app);
        view.preview_element(40, Some([20, 16]), None, 0).unwrap();
        let scrolled = wait_for(&mut app, &events, |event| match event {
            Event::ElementOverlay(40, json) => Some(json),
            _ => None,
        });
        let scrolled: serde_json::Value = serde_json::from_str(&scrolled).unwrap();
        assert_eq!(scrolled[0]["height"].as_f64(), Some(100.0));
        assert!(scrolled[0]["y"].as_f64() < rect[0]["y"].as_f64());
        // Observe the presented frame. A script reading layout can itself wake an idle page.
        let wait_for_banner = |app: &mut Ladybird, view: &mut WebView, visible: bool| {
            let expected = if visible { [0, 255, 0] } else { [255; 3] };
            let deadline = Instant::now() + Duration::from_secs(20);
            while view.frame().unwrap().is_none_or(|frame| {
                let pixels = view.copy_frame(&frame).unwrap();
                pixels[16 * frame.stride + 400 * 4..][..3] != expected
            }) {
                assert!(
                    Instant::now() < deadline,
                    "expected banner visible={visible}"
                );
                app.wait(Some(Duration::from_millis(20))).unwrap();
            }
        };
        wait_for_banner(&mut app, &mut view, true);
        // The outline is asked for before the page can handle the wheel, and nothing else follows.
        view.mouse_event(MouseEvent {
            kind: MouseKind::Wheel,
            x: 20,
            y: 16,
            button: 0,
            buttons: 0,
            modifiers: 0,
            wheel: (0.0, 30.0),
            precise: false,
            phase: WheelPhase::None,
            clicks: 0,
            locked_movement: None,
            press: 0,
            link_click: LinkClick::Engine,
        })
        .unwrap();
        view.preview_element(46, Some([20, 16]), None, 0).unwrap();
        let top = scrolled[0]["y"].as_f64().unwrap() - 30.0;
        wait_for(&mut app, &events, |event| match event {
            Event::ElementOverlay(46, json) => {
                let rect: serde_json::Value = serde_json::from_str(&json).unwrap();
                rect[0]["y"].as_f64().filter(|y| (y - top).abs() < 0.5)
            }
            _ => None,
        });
        view.pick_element(42, [20, 16]).unwrap();
        let path = wait_for(&mut app, &events, |event| match event {
            Event::PickedElement {
                request_id: 42,
                path,
            } => Some(path),
            _ => None,
        });
        let steps: serde_json::Value = serde_json::from_str(&path).unwrap();
        assert_eq!(steps["path"][0]["tag"], "div");
        assert!(steps["path"][0].get("id").is_none());
        assert_eq!(steps["path"][1]["id"], "promotion");
        // Rules name neither of two classes that differ only by case, which a page in quirks mode mixes up.
        assert_eq!(
            steps["path"][1]["classes"],
            serde_json::json!(["", "promo"])
        );
        let promo = 0b10;
        view.preview_element(43, None, Some(1), promo).unwrap();
        // The page changes after it answered the preview, whose reply is still unread at the recheck.
        press('n', &mut view);
        std::thread::sleep(Duration::from_millis(500));
        view.recheck_element(44, 1).unwrap();
        let checked = wait_for(&mut app, &events, |event| match event {
            Event::PickedElement {
                request_id: 44,
                path,
            } => Some(path),
            _ => None,
        });
        let checked: serde_json::Value = serde_json::from_str(&checked).unwrap();
        assert_eq!(checked["path"][0]["id"], "promotion");
        assert_eq!(
            checked["path"][0]["classes"],
            serde_json::json!(["promo", ""])
        );
        view.preview_element(45, None, Some(1), promo).unwrap();
        let similar = wait_for(&mut app, &events, |event| match event {
            Event::ElementOverlay(45, json) => Some(json),
            _ => None,
        });
        let similar: serde_json::Value = serde_json::from_str(&similar).unwrap();
        assert_eq!(similar.as_array().unwrap().len(), 3);
        view.preview_element(0, None, None, 0).unwrap();
        view.set_shields(true, &[], Some(c"127.0.0.1###promotion > div:nth-child(1)"))
            .unwrap();
        wait_for_banner(&mut app, &mut view, false);
        view.set_shields(true, &[], Some(c"")).unwrap();
        wait_for_banner(&mut app, &mut view, true);
        view.load(&format!("{origin}/quirks")).unwrap();
        title_is("BackCompat", &mut app);
        view.pick_element(47, [20, 16]).unwrap();
        let path = wait_for(&mut app, &events, |event| match event {
            Event::PickedElement {
                request_id: 47,
                path,
            } => Some(path),
            _ => None,
        });
        let steps: serde_json::Value = serde_json::from_str(&path).unwrap();
        let link = &steps["path"][0];
        assert_eq!(link["tag"], "a");
        assert_eq!(link["classes"], serde_json::json!(["", "wide"]));
        let mut peers: Vec<_> = link["peers"].as_array().unwrap().iter().collect();
        peers.sort_by_key(|count| count[0].as_u64());
        assert_eq!(
            serde_json::json!(peers),
            serde_json::json!([[0, 1], [2, 1], [3, 1]])
        );
        assert_eq!(link["siblings"], serde_json::json!([[3, 1]]));
        view.preview_element(48, None, Some(0), 0b10).unwrap();
        let wide = wait_for(&mut app, &events, |event| match event {
            Event::ElementOverlay(48, json) => Some(json),
            _ => None,
        });
        let wide: serde_json::Value = serde_json::from_str(&wide).unwrap();
        assert_eq!(wide.as_array().unwrap().len(), 2);
        view.load(&format!("{origin}/tags")).unwrap();
        title_is("2,2,3", &mut app);
        for (request, y, tag, classes, peers) in [
            (50, 28, "a", ["", "wide"].as_slice(), None),
            (52, 68, "foreignobject", &["slot"], Some(2)),
            (54, 140, "foreignObject", &["slot"], Some(3)),
        ] {
            view.pick_element(request, [20, y]).unwrap();
            let path = wait_for(&mut app, &events, |event| match event {
                Event::PickedElement { request_id, path } if request_id == request => Some(path),
                _ => None,
            });
            let steps: serde_json::Value = serde_json::from_str(&path).unwrap();
            let path = steps["path"].as_array().unwrap();
            let index = path.iter().position(|step| step["tag"] == tag).unwrap();
            assert_eq!(path[index]["classes"], serde_json::json!(classes));
            let Some(peers) = peers else { continue };
            assert_eq!(
                path[index]["peers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|count| count[0] == 1)
                    .map(|count| count[1].as_u64().unwrap())
                    .sum::<u64>(),
                peers
            );
            view.preview_element(request + 1, None, Some(index as u8), 1)
                .unwrap();
            let outlines = wait_for(&mut app, &events, |event| match event {
                Event::ElementOverlay(id, json) if id == request + 1 => Some(json),
                _ => None,
            });
            let outlines: serde_json::Value = serde_json::from_str(&outlines).unwrap();
            assert_eq!(outlines.as_array().unwrap().len() as u64, peers);
        }
    }
    for (restore, expected, gpc) in [
        (true, "cookies:persistent=1,session=1", true),
        (false, "cookies:persistent=1", true),
        (true, "cookies:persistent=1", false),
    ] {
        let (mut app, mut view, events) = start(restore, gpc);
        let mut private = app
            .create_view_in(2, 60.0, ContextKey::Private(ProfileId::DEFAULT))
            .unwrap();
        private.resize(800, 600, 1.0).unwrap();
        for (target, mode) in [(&mut view, "regular"), (&mut private, "private")] {
            let marker = format!("#gpc-{mode}");
            target.load(&format!("{origin}/gpc{marker}")).unwrap();
            let title = wait_for(&mut app, &events, |event| match event {
                Event::Title(s) if s.starts_with(&marker) => Some(s),
                _ => None,
            });
            let header = if gpc { "1" } else { "absent" };
            assert_eq!(
                title,
                format!("{marker}:{gpc}:{header}:{header}:{header}"),
                "{mode}: JS, navigation, page fetch, worker fetch"
            );
        }
        view.load(&format!("{origin}/cookies")).unwrap();
        let title = wait_for(&mut app, &events, |event| match event {
            Event::Title(s) if s.starts_with("cookies:") => Some(s),
            _ => None,
        });
        assert_eq!(title, expected);
    }
}
