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
        let (tag, after) = read_tag(&rest[start + 1..]);
        rest = after;
        match tag.name.as_str() {
            "h3" => {
                let (title, after) = until_close(rest, "/h3");
                rest = after;
                pending = Some(Open {
                    named: true,
                    toolbar: tag
                        .toolbar
                        .is_some_and(|v| decode(v).eq_ignore_ascii_case("true")),
                    node: Node::folder(title, tag.seconds(), Vec::new()),
                });
            }
            "dl" => {
                if stack.len() >= 128 {
                    return Import::default();
                }
                stack.push(pending.take().unwrap_or_default());
            }
            "/dl" => {
                if let Some(done) = stack.pop() {
                    stack.last_mut().unwrap_or(&mut root).adopt(done);
                }
            }
            "a" => {
                let (title, after) = until_close(rest, "/a");
                rest = after;
                if let Some(url) = tag.href.filter(|url| !url.is_empty()) {
                    let link = Node::link(title, decode(url), tag.seconds());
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

#[derive(Default)]
struct Tag<'a> {
    name: String,
    href: Option<&'a str>,
    toolbar: Option<&'a str>,
    added: Option<&'a str>,
}

impl Tag<'_> {
    fn seconds(&self) -> u64 {
        self.added.and_then(|v| decode(v).parse().ok()).unwrap_or(0)
    }
}

/// Read from just after '<'. Only a quote starting an attribute value opens a quoted string.
fn read_tag(mut rest: &str) -> (Tag<'_>, &str) {
    if let Some(comment) = rest.strip_prefix("!--") {
        return (
            Tag::default(),
            comment.split_once("-->").map_or("", |(_, after)| after),
        );
    }
    let boundary = |c: char| c.is_ascii_whitespace() || matches!(c, '<' | '>');
    let (name, after) = rest.split_at(rest.find(boundary).unwrap_or(rest.len()));
    let mut tag = Tag {
        name: name.trim_end_matches('/').to_ascii_lowercase(),
        ..Tag::default()
    };
    rest = after;
    loop {
        rest = rest.trim_ascii_start();
        if let Some(after) = rest.strip_prefix('>') {
            return (tag, after);
        }
        if rest.is_empty() || rest.starts_with('<') {
            return (Tag::default(), rest);
        }
        let end = rest.find(|c| boundary(c) || c == '=').unwrap_or(rest.len());
        let key = &rest[..end];
        rest = rest[end..].trim_ascii_start();
        let Some(value) = rest.strip_prefix('=') else {
            continue;
        };
        let value = value.trim_ascii_start();
        let (value, after) = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => {
                let Some(pair) = value[1..].split_once(quote) else {
                    return (Tag::default(), "");
                };
                pair
            }
            _ => value.split_at(value.find(boundary).unwrap_or(value.len())),
        };
        rest = after;
        if key.eq_ignore_ascii_case("href") {
            tag.href.get_or_insert(value);
        } else if key.eq_ignore_ascii_case("add_date") {
            tag.added.get_or_insert(value);
        } else if key.eq_ignore_ascii_case("personal_toolbar_folder") {
            tag.toolbar.get_or_insert(value);
        }
    }
}

/// Leave the next entry or list for the outer parser when the closing tag is missing.
fn until_close<'a>(mut rest: &'a str, close: &str) -> (String, &'a str) {
    let mut title = String::new();
    while let Some(at) = rest.find('<') {
        title.push_str(&rest[..at]);
        let (tag, after) = read_tag(&rest[at + 1..]);
        if tag.name == close {
            return (decode(title.trim()), after);
        }
        if matches!(tag.name.as_str(), "dt" | "dd" | "dl" | "/dl" | "a" | "h3") {
            return (decode(title.trim()), &rest[at..]);
        }
        rest = after;
    }
    title.push_str(rest);
    (decode(title.trim()), "")
}

fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest
            .bytes()
            .take(9)
            .position(|b| b == b';')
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
