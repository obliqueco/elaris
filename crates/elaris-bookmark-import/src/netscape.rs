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
                    toolbar: attribute(tag, "personal_toolbar_folder").is_some_and(|v| v == "true"),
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
        if done.named {
            self.node.children.push(done.into_node());
        } else {
            self.node.children.extend(done.node.children);
        }
    }

    fn into_node(self) -> Node {
        if self.toolbar {
            Node::folder(TOOLBAR, self.node.added, self.node.children)
        } else {
            self.node
        }
    }
}

const TOOLBAR: &str = "\u{0}toolbar";

/// The top-level folder the file marks as the bar becomes the bar; the rest stay as folders.
fn split(top: Vec<Node>) -> Import {
    let mut import = Import::default();
    for node in top {
        if node.url.is_none() && node.title == TOOLBAR {
            import.bar.extend(node.children);
        } else {
            import.other.push(node);
        }
    }
    import
}

/// The text before the closing tag `close`, decoded, and what follows the tag.
fn until_close<'a>(rest: &'a str, close: &str) -> (String, &'a str) {
    let lower = rest.to_ascii_lowercase();
    let at = lower.find(close).unwrap_or(rest.len());
    let after = rest[at..].find('>').map_or("", |end| &rest[at + end + 1..]);
    (decode(strip_tags(&rest[..at]).trim()), after)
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
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let boundary = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let value = tag[from..]
            .trim_start()
            .strip_prefix('=')
            .map(str::trim_start);
        let (true, Some(value)) = (boundary, value) else {
            continue;
        };
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
        let value = match quote {
            Some(quote) => value[1..].split(quote).next()?,
            None => value.split(char::is_whitespace).next()?,
        };
        return Some(decode(value));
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
