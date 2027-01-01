// SPDX-License-Identifier: GPL-3.0-only

use super::*;

fn value(content: &str, theme: &Theme) -> El {
    text(content)
        .w_full()
        .font(type_::MONO_CAPTION.mono())
        .wrap_anywhere()
        .color(theme.text)
        .selectable(true)
}

fn field(label: &str, content: &str, theme: &Theme) -> El {
    row()
        .w_full()
        .gap(space::S2)
        .child(
            text(label)
                .font(type_::LABEL)
                .color(theme.text_muted)
                .w(114.0)
                .wrap_anywhere()
                .selectable(true),
        )
        .child(value(content, theme).w(0.0).min_w(0.0).grow(1.0))
}

fn group(label: &str, theme: &Theme) -> El {
    text(label)
        .font(type_::LABEL)
        .color(theme.syntax()[0])
        .pt(space::S2)
}

fn headers(entry: &Entry, theme: &Theme) -> El {
    let request = &entry.request;
    let mut body = col()
        .w_full()
        .gap(space::S1)
        .child(field("Request URL", &request.url, theme))
        .child(field("Method", &request.method, theme))
        .child(field("Initiator", &request.initiator, theme));
    if let Some(r) = &entry.response {
        let status = format!("{} {}", r.status, r.reason.as_deref().unwrap_or(""));
        body = body.child(field("Status", &status, theme));
        if !r.cache.is_empty() {
            body = body.child(field("Cache", &r.cache, theme));
        }
        body = body
            .child(group("Response headers", theme))
            .children(r.headers.iter().map(|(k, v)| field(k, v, theme)));
    }
    if !request.headers.is_empty() {
        body = body
            .child(group("Request headers", theme))
            .children(request.headers.iter().map(|(k, v)| field(k, v, theme)));
    }
    if let Some(payload) = &request.payload {
        body = body.child(group("Request payload", theme)).child(preview(
            payload,
            request.truncated,
            theme,
        ));
    }
    body
}

fn preview(content: &str, truncated: bool, theme: &Theme) -> El {
    col()
        .w_full()
        .gap(space::S1)
        .children(truncated.then(|| group("Preview limited to 32 KiB", theme)))
        .child(value(
            if content.is_empty() {
                "Empty body"
            } else {
                content
            },
            theme,
        ))
}

fn detail(entry: &Entry, index: usize, theme: &Theme) -> El {
    if index == 0 {
        return headers(entry, theme);
    }
    let Some(t) = &entry.transfer else {
        return value("Waiting for response…", theme);
    };
    if index == 1 {
        return match &t.preview {
            Some(body) => preview(body, t.truncated, theme),
            None => value("No text preview available.", theme),
        };
    }
    col()
        .w_full()
        .gap(space::S2)
        .child(field("DNS lookup", &time(t.dns), theme))
        .child(field("Connection", &time(t.connect), theme))
        .child(field("First byte", &time(t.wait), theme))
        .child(field("Download", &time(t.download), theme))
        .child(hairline(theme.separator))
        .child(field("Total time", &time(t.elapsed), theme))
        .child(field("Size", &size(t.size), theme))
}

pub(super) fn view(id: TabId, entry: &Entry, index: usize, theme: &Theme) -> El {
    let mut bar = row().w_full().center_y().padding(space::S1);
    for (i, label) in ["Headers", "Response", "Timing"].into_iter().enumerate() {
        bar = bar.child(
            button(label, theme, index == i)
                .key(format!("network-detail-{i}"))
                .on_press(update_tools(id, move |t| t.network.detail = i)),
        );
    }
    bar = bar.child(el().grow(1.0)).child(
        icon_button_style(
            "network-close",
            "Close request details",
            &icons::CLOSE,
            26.0,
            theme,
        )
        .on_press(update_tools(id, |t| t.network.selected = None)),
    );
    let body = scroll("network-details")
        .key(format!("request-{}-details-{index}", entry.request.id))
        .padding(space::S2)
        .children(
            entry
                .transfer
                .as_ref()
                .and_then(|t| t.error.as_ref())
                .map(|error| value(error, theme).color(theme.danger)),
        )
        .child(detail(entry, index, theme));
    col()
        .w_full()
        .h(0.0)
        .min_h(0.0)
        .grow(1.2)
        .child(hairline(theme.separator))
        .child(bar)
        .child(hairline(theme.separator))
        .child(body)
}
