// SPDX-License-Identifier: GPL-3.0-only

use super::Browser;
use crate::engine::ViewCommand;
use crate::tab::{Tab, TabId};
use elaris::engine_api::devtools::{Command, Event, Message, Node, Overlay, ScriptText, Source};
use elaris_ui::TextEdit;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};

pub(crate) mod network;
pub(crate) mod responsive;

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Panel {
    #[default]
    Elements,
    Console,
    Sources,
    Network,
}

#[derive(Default)]
pub(crate) struct Tree {
    nodes: Vec<Node>,
    index: HashMap<i64, usize>,
    expanded: HashSet<i64>,
    pub visible: Vec<(usize, usize)>,
    pub revision: u64,
}

impl Tree {
    pub fn get(&self, id: i64) -> Option<&Node> {
        self.index.get(&id).map(|&i| &self.nodes[i])
    }

    pub fn row(&self, row: usize) -> (&Node, usize, bool, bool) {
        let (i, depth) = self.visible[row];
        let node = &self.nodes[i];
        let children = self.nodes.get(i + 1).is_some_and(|n| n.parent == node.id);
        (node, depth, children, self.expanded.contains(&node.id))
    }

    pub fn path(&self, id: i64) -> Vec<i64> {
        let mut path = Vec::new();
        let mut current = self.index.get(&id).copied();
        while let Some(i) = current {
            let node = &self.nodes[i];
            path.push(node.id);
            current = self
                .index
                .get(&node.parent)
                .copied()
                .filter(|&parent| parent < i);
        }
        path.reverse();
        path
    }

    pub fn toggle(&mut self, id: i64) {
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        self.rebuild();
    }

    fn rebuild(&mut self) {
        self.visible.clear();
        let mut path = Vec::new();
        for (i, node) in self.nodes.iter().enumerate() {
            while path
                .last()
                .is_some_and(|&(parent, _)| parent != node.parent)
            {
                path.pop();
            }
            let visible = node.parent == 0 || path.last().is_some_and(|&(_, open)| open);
            if visible {
                self.visible.push((i, path.len()));
            }
            path.push((node.id, visible && self.expanded.contains(&node.id)));
        }
        self.revision += 1;
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub document: u64,
    pub width: f32,
    pub panel: Panel,
    watching: bool,
    pub responsive: responsive::Responsive,
    inspected_viewport: Option<(i32, i32, f64)>,
    pub detail: usize,
    pub tree: Tree,
    pub selected: i64,
    pub reveal: u64,
    pub picking: bool,
    pub hover: i64,
    pub overlay: Overlay,
    pub pointer: [f32; 4],
    pub styles: Value,
    pub computed: Vec<(String, String)>,
    pub layout: Vec<(String, String)>,
    pub properties_revision: u64,
    pub name: TextEdit,
    pub value: TextEdit,
    pub filter: TextEdit,
    pub prompt: TextEdit,
    history: Option<(u64, String)>,
    pub log: VecDeque<Message>,
    pub log_revision: u64,
    pub level: usize,
    pub network: network::Network,
    pub sources: Vec<Source>,
    pub source: Option<(i64, u64)>,
    pub code: ScriptText,
    pub source_revision: u64,
    pub inline: bool,
    pub snippet: TextEdit,
    pub scratch: bool,
    pub editor_height: f32,
    pub error: Option<String>,
    pending_pick: Option<i64>,
}

fn node_value<'a>(node: &'a Node, name: &str) -> &'a str {
    if node.r#type == "element" {
        node.attributes.get(name).map_or("", String::as_str)
    } else {
        &node.text
    }
}

impl State {
    pub fn open() -> Self {
        Self {
            width: 464.0,
            watching: true,
            ..Self::default()
        }
    }

    pub fn watch_elements(&mut self, active: bool) -> Option<Command> {
        let visible = active && self.panel == Panel::Elements;
        if self.watching == visible {
            return None;
        }
        self.watching = visible;
        self.hover = 0;
        Some(Command::Elements { visible })
    }

    pub fn inspect_viewport(&mut self, viewport: Option<(i32, i32, f64)>) -> Option<Command> {
        if self.responsive.dragging() || self.inspected_viewport == viewport {
            return None;
        }
        self.inspected_viewport = viewport;
        self.hover = 0;
        (self.watching && self.tree.get(self.selected)?.r#type == "element").then_some(
            Command::Inspect {
                node: self.selected,
            },
        )
    }

    pub fn affects_view(&self, document: u64, event: &Event) -> bool {
        match event {
            Event::Reset | Event::Unavailable => true,
            _ if self.document != document => false,
            Event::Console(_) => self.panel == Panel::Console,
            Event::Network(_) => self.panel == Panel::Network,
            Event::Sources { .. } => self.panel == Panel::Sources,
            Event::Source {
                document, script, ..
            } => self.panel == Panel::Sources && self.source == Some((*document, *script)),
            Event::Styles { node, .. } => {
                self.watching && *node == self.selected && self.detail == 0
            }
            Event::Computed { node, .. } => {
                self.watching && *node == self.selected && self.detail == 1
            }
            Event::Layout { node, .. } => {
                self.watching && *node == self.selected && self.detail == 2
            }
            Event::Tree { .. } => self.watching,
            Event::Hover { node, value } => {
                self.watching && (*node != self.hover || *value != self.overlay)
            }
            Event::Picked { .. } | Event::Error { .. } => true,
            Event::Edited => false,
        }
    }

    pub fn edit(&mut self, name: &str) {
        self.name.replace_text(name);
        let value = self
            .tree
            .get(self.selected)
            .map_or("", |n| node_value(n, name));
        self.value.replace_text(value);
    }

    pub fn override_style(&mut self, name: &str, value: &str) {
        if self.name.text != "style" {
            self.edit("style");
        }
        let css = self.value.text.trim_end();
        let separator = if css.is_empty() {
            ""
        } else if css.ends_with(';') {
            " "
        } else {
            "; "
        };
        let mut draft = format!("{css}{separator}{name}: ");
        let start = draft.len();
        draft.push_str(value);
        draft.push(';');
        self.value.replace_text(draft);
        self.value.set_selection(start, start + value.len());
    }

    pub fn apply(&mut self) -> Option<Command> {
        let node = self.selected;
        let text = self.value.text.clone();
        let target = self.tree.get(node)?;
        self.error = None;
        match target.r#type.as_str() {
            "element" => {
                let name = self.name.text.trim().to_owned();
                if name.is_empty()
                    || name.contains([' ', '\t', '\r', '\n', '\0', '"', '\'', '=', '>', '<', '/'])
                {
                    self.error = Some("Enter a valid attribute name.".into());
                    return None;
                }
                Some(Command::Attribute { node, name, text })
            }
            "text" | "comment" => Some(Command::Text { node, text }),
            _ => None,
        }
    }

    pub fn select(&mut self, node: i64) -> Option<Command> {
        let target = self.tree.get(node)?;
        let element = target.r#type == "element";
        self.selected = node;
        self.error = None;
        self.styles = Value::Null;
        self.computed.clear();
        self.layout.clear();
        self.edit(if element { "style" } else { "" });
        element.then_some(Command::Inspect { node })
    }

    fn reveal_node(&mut self, node: i64) -> Option<Command> {
        self.tree.expanded.extend(self.tree.path(node));
        self.tree.rebuild();
        self.reveal += 1;
        self.select(node)
    }

    fn update_tree(&mut self, nodes: Vec<Node>) -> Option<Command> {
        let synced = self
            .tree
            .get(self.selected)
            .is_some_and(|node| self.value.text == node_value(node, &self.name.text));
        self.tree.nodes = nodes;
        self.tree.index = self
            .tree
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        self.tree
            .expanded
            .retain(|id| self.tree.index.contains_key(id));
        if let Some(id) = self
            .pending_pick
            .take()
            .filter(|id| self.tree.index.contains_key(id))
        {
            return self.reveal_node(id);
        }
        if let Some(target) = self.tree.get(self.selected) {
            let element = target.r#type == "element";
            let current = node_value(target, &self.name.text);
            if synced && self.value.text != current {
                self.value.replace_text(current);
            }
            self.tree.rebuild();
            return element.then_some(Command::Inspect {
                node: self.selected,
            });
        }
        let node = self
            .tree
            .nodes
            .iter()
            .find(|n| n.name.eq_ignore_ascii_case("body"))
            .or_else(|| self.tree.nodes.first())
            .map_or(0, |n| n.id);
        self.reveal_node(node)
    }

    pub fn push(&mut self, mut message: Message) {
        self.log_revision += 1;
        if self.log.len() >= 500 {
            self.log.pop_front();
        }
        if !message.args.is_empty() {
            message.message = message
                .args
                .drain(..)
                .map(|v| match v {
                    Value::String(s) => s,
                    other => other.to_string(),
                })
                .collect::<Vec<_>>()
                .join(" ");
        }
        self.log.push_back(message);
    }

    pub fn evaluate(&mut self) -> Option<Command> {
        let text = self.prompt.text.trim().to_string();
        if text.is_empty() {
            return None;
        }
        self.prompt.replace_text("");
        self.history = None;
        self.push(Message {
            level: "input".into(),
            message: text.clone(),
            ..Message::default()
        });
        Some(Command::Evaluate { text })
    }

    pub fn clear_log(&mut self) {
        self.log.clear();
        self.history = None;
        self.log_revision += 1;
    }

    pub fn recall(&mut self, previous: bool) -> bool {
        let prompt = &mut self.prompt;
        if prompt.is_composing()
            || prompt.anchor != prompt.focus
            || previous && prompt.text[..prompt.focus].contains('\n')
            || !previous && prompt.text[prompt.focus..].contains('\n')
        {
            return false;
        }
        let first = self.log_revision - self.log.len() as u64;
        let cursor = self.history.as_ref().map_or(self.log_revision, |h| h.0);
        let mut inputs = self.log.iter().enumerate().filter_map(|(i, entry)| {
            let key = first + i as u64;
            (entry.level == "input" && if previous { key < cursor } else { key > cursor })
                .then_some((key, &entry.message))
        });
        let next = if previous {
            inputs.next_back()
        } else {
            inputs.next()
        };
        if let Some((key, text)) = next {
            self.history
                .get_or_insert_with(|| (key, prompt.text.clone()))
                .0 = key;
            prompt.replace_text(text);
        } else if !previous && let Some((_, draft)) = self.history.take() {
            prompt.replace_text(draft);
        } else {
            return false;
        }
        true
    }

    pub fn receive(&mut self, document: u64, event: Event) -> Option<Command> {
        match event {
            Event::Unavailable => {
                self.error = Some("This page can’t be inspected right now.".into())
            }
            Event::Reset => {
                *self = Self {
                    document,
                    panel: self.panel,
                    watching: self.watching,
                    responsive: std::mem::take(&mut self.responsive),
                    inspected_viewport: self.inspected_viewport,
                    width: self.width,
                    detail: self.detail,
                    network: std::mem::take(&mut self.network),
                    ..Self::default()
                };
                return (self.panel == Panel::Sources).then_some(Command::Sources);
            }
            _ if self.document != document => return None,
            Event::Tree { nodes } if self.watching => {
                return self.update_tree(nodes);
            }
            Event::Picked { node } => {
                self.picking = false;
                self.hover = 0;
                self.panel = Panel::Elements;
                if self.tree.get(node).is_some() {
                    return self.reveal_node(node);
                }
                self.pending_pick = Some(node);
                return Some(Command::Refresh);
            }
            Event::Hover { node, value } if self.watching => {
                self.hover = node;
                self.overlay = value;
            }
            Event::Layout { node, value } if node == self.selected => {
                self.layout = properties(value);
                self.properties_revision += 1;
            }
            Event::Styles { node, value } if node == self.selected => self.styles = value,
            Event::Computed { node, value } if node == self.selected => {
                self.computed = properties(value);
                self.properties_revision += 1;
            }
            Event::Console(message) => self.push(message),
            Event::Network(event) => self.network.receive(event),
            Event::Sources { sources } => {
                self.source_revision += 1;
                self.sources = sources;
                if let Some(s) = self
                    .sources
                    .iter()
                    .find(|s| s.inline)
                    .or(self.sources.first())
                    && !self
                        .sources
                        .iter()
                        .any(|s| self.source == Some((s.document, s.script)))
                {
                    return Some(self.show_source(s.document, s.script, s.inline));
                }
            }
            Event::Source {
                document,
                script,
                text,
            } if self.source == Some((document, script)) => self.code = text,
            Event::Error { message } => self.error = Some(message),
            _ => {}
        }
        None
    }

    pub fn show_source(&mut self, document: i64, script: u64, inline: bool) -> Command {
        self.source = Some((document, script));
        self.inline = inline;
        self.code = ScriptText::default();
        Command::Source { document, script }
    }
}

fn properties(value: Value) -> Vec<(String, String)> {
    let Value::Object(values) = value else {
        return Vec::new();
    };
    values
        .into_iter()
        .map(|(key, value)| {
            (
                key,
                match value {
                    Value::String(text) => text,
                    other => other.to_string(),
                },
            )
        })
        .collect()
}

impl Tab {
    pub(crate) fn responsive(&self) -> Option<&responsive::Responsive> {
        let r = &self.devtools.as_ref()?.responsive;
        (r.enabled && !self.wants_fullscreen() && !self.reading() && !self.is_internal())
            .then_some(r)
    }
}

impl Browser {
    pub(crate) fn devtools_mut(&mut self, id: TabId) -> Option<&mut State> {
        self.tab_mut(id)?.devtools.as_deref_mut()
    }

    pub(crate) fn inspect(&self, id: TabId, command: Command) {
        if let Some(tools) = self.tab(id).and_then(|tab| tab.devtools.as_ref()) {
            self.send(id, ViewCommand::DevTools(tools.document, command));
        }
    }

    pub(crate) fn toggle_devtools(&mut self, id: TabId, context: bool) {
        self.exit_reader(id);
        let Some(tab) = self
            .tab_mut(id)
            .filter(|tab| !tab.is_internal() && !tab.asleep)
        else {
            return;
        };
        if tab.devtools.is_some() && !context {
            tab.devtools = None;
            self.send(id, ViewCommand::DevTools(0, Command::Close));
        } else {
            let tools = tab.devtools.get_or_insert_with(|| Box::new(State::open()));
            tools.panel = Panel::Elements;
            tools.watching = true;
            self.inspect(id, Command::Open { context });
        }
    }
}
