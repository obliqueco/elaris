// SPDX-License-Identifier: GPL-3.0-only

//! The Netscape bookmark file: the HTML every browser exports and imports.

use elaris_core::bookmarks::{Bookmark, Bookmarks};

use crate::{Import, Node};

pub(crate) fn parse(html: &str) -> Import {
    let mut root = Open::default();
    let mut stack: Vec<Open> = Vec::new();
    // A folder's heading comes before the list holding its contents.
    let mut pending: Option<Open> = None;
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        if let Some(comment) = rest.strip_prefix("!--") {
            let Some(end) = comment.find("-->") else {
                break;
            };
            rest = &comment[end + 3..];
            continue;
        }
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..end];
        rest = &rest[end + 1..];
        let name = tag
            .split(|c: char| c.is_whitespace() || c == '/')
            .find(|part| !part.is_empty())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let closing = tag.starts_with('/');
        match (name.as_str(), closing) {
            ("h3", false) => {
                let (title, after) = until_close(rest, "</h3");
                rest = after;
                pending = Some(Open {
                    named: true,
                    toolbar: attribute(tag, "personal_toolbar_folder")
                        .is_some_and(|v| v.eq_ignore_ascii_case("true")),
                    node: Node::folder(title, seconds(tag), Vec::new()),
                });
            }
            ("dl", false) => {
                if stack.len() >= 128 {
                    return Import::default();
                }
                stack.push(pending.take().unwrap_or_default());
            }
            ("dl", true) => {
                if let Some(done) = stack.pop() {
                    stack.last_mut().unwrap_or(&mut root).adopt(done);
                }
            }
            ("a", false) => {
                let (title, after) = until_close(rest, "</a");
                rest = after;
                if let Some(url) = attribute(tag, "href").filter(|url| !url.is_empty()) {
                    let link = Node::link(title, url, seconds(tag));
                    stack
                        .last_mut()
                        .unwrap_or(&mut root)
                        .node
                        .children
                        .push(link);
                }
            }
            _ => {}
        }
    }
    // Unclosed lists still count.
    while let Some(done) = stack.pop() {
        stack.last_mut().unwrap_or(&mut root).adopt(done);
    }
    split(root.node.children)
}

/// A list being read: a folder when a heading named it, else an unnamed wrapper, such as the
/// one around the whole file. `toolbar` is whether the file marks it as the bookmarks bar.
#[derive(Default)]
struct Open {
    named: bool,
    toolbar: bool,
    node: Node,
}

impl Open {
    /// Takes a finished list as a child; an unnamed one hands over its contents instead.
    fn adopt(&mut self, done: Self) {
        let mut nodes = if done.named {
            vec![done.into_node()]
        } else {
            done.node.children
        };
        // Only a top-level folder can become the bar, so one inside a folder is an ordinary folder.
        if self.named {
            for node in &mut nodes {
                if let Some(title) = node.title.strip_prefix(TOOLBAR) {
                    node.title = title.to_owned();
                }
            }
        }
        self.node.children.append(&mut nodes);
    }

    fn into_node(mut self) -> Node {
        if self.toolbar {
            self.node.title.insert_str(0, TOOLBAR);
        }
        self.node
    }
}

/// Goes before the title of a folder the file marks as the bar, until its place is known.
const TOOLBAR: &str = "\u{0}toolbar";

/// The top-level folder the file marks as the bar becomes the bar; the rest stay as folders.
fn split(top: Vec<Node>) -> Import {
    let mut import = Import::default();
    for node in top {
        if node.url.is_none() && node.title.starts_with(TOOLBAR) {
            import.bar.extend(node.children);
        } else {
            import.other.push(node);
        }
    }
    import
}

/// A title's text, decoded, and what follows it. The title ends at its closing tag `close` or, when
/// that is missing, at the next entry or list.
fn until_close<'a>(rest: &'a str, close: &str) -> (String, &'a str) {
    let ends = [close, "<dt", "<dd", "<dl", "</dl", "<a", "<h3"];
    let at = rest
        .match_indices('<')
        .find(|(at, _)| ends.iter().any(|tag| starts_tag(&rest[*at..], tag)))
        .map_or(rest.len(), |(at, _)| at);
    let (title, after) = rest.split_at(at);
    (decode(strip_tags(title).trim()), after)
}

/// Whether `text` starts with `tag`, ignoring case. `</abbr>` does not start with `</a`.
fn starts_tag(text: &str, tag: &str) -> bool {
    let Some((start, after)) = text.split_at_checked(tag.len()) else {
        return false;
    };
    start.eq_ignore_ascii_case(tag)
        && after.starts_with(|c: char| c.is_whitespace() || matches!(c, '/' | '>'))
}

fn strip_tags(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in text.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

/// An attribute's decoded value, matched ignoring case.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag.trim_start();
    let after_name = rest
        .find(|c: char| c.is_whitespace() || c == '/')
        .unwrap_or(rest.len());
    rest = &rest[after_name..];
    while !rest.is_empty() {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() {
            break;
        }
        let key_end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '=' | '/'))
            .unwrap_or(rest.len());
        let key = &rest[..key_end];
        rest = rest[key_end..].trim_start();
        let Some(after_eq) = rest.strip_prefix('=') else {
            continue;
        };
        let after_eq = after_eq.trim_start();
        let (value, tail) = match after_eq.chars().next() {
            Some(q @ ('"' | '\'')) => {
                let inner = &after_eq[1..];
                match inner.find(q) {
                    Some(end) => (&inner[..end], &inner[end + 1..]),
                    None => (inner, ""),
                }
            }
            _ => {
                let end = after_eq.find(char::is_whitespace).unwrap_or(after_eq.len());
                (&after_eq[..end], &after_eq[end..])
            }
        };
        if key.eq_ignore_ascii_case(name) {
            return Some(decode(value));
        }
        rest = tail;
    }
    None
}

fn seconds(tag: &str) -> u64 {
    attribute(tag, "add_date")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest
            .find(';')
            .filter(|end| *end <= 8)
            .and_then(|end| Some((end, entity(&rest[1..end])?)));
        match entity {
            Some((end, c)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let digits = name.strip_prefix('#')?;
            let code = match digits.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => digits.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

/// Writes the bookmarks as a Netscape bookmark file, the format every browser imports.
pub fn export_html(bookmarks: &Bookmarks) -> String {
    let mut out = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
         <!-- This is an automatically generated file.\n     It will be read and overwritten.\n     DO NOT EDIT! -->\n\
         <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
         <TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n",
    );
    let [bar, other] = bookmarks.roots();
    write_folder(&mut out, bar, 1, true);
    write_folder(&mut out, other, 1, false);
    out.push_str("</DL><p>\n");
    out
}

fn write_folder(out: &mut String, folder: &Bookmark, depth: usize, toolbar: bool) {
    let pad = "    ".repeat(depth);
    let toolbar = if toolbar {
        " PERSONAL_TOOLBAR_FOLDER=\"true\""
    } else {
        ""
    };
    out.push_str(&format!(
        "{pad}<DT><H3 ADD_DATE=\"{}\"{toolbar}>{}</H3>\n{pad}<DL><p>\n",
        folder.added,
        escape(&folder.title),
    ));
    for child in folder.children() {
        match child.url() {
            Some(url) => out.push_str(&format!(
                "{pad}    <DT><A HREF=\"{}\" ADD_DATE=\"{}\">{}</A>\n",
                escape(url),
                child.added,
                escape(&child.title),
            )),
            None => write_folder(out, child, depth + 1, false),
        }
    }
    out.push_str(&format!("{pad}</DL><p>\n"));
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
