// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Command {
    Open {
        context: bool,
    },
    Close,
    Elements {
        visible: bool,
    },
    Refresh,
    Record {
        enabled: bool,
    },
    Hover {
        x: i32,
        y: i32,
    },
    Pick {
        x: i32,
        y: i32,
    },
    Clear,
    Highlight {
        node: i64,
    },
    Inspect {
        node: i64,
    },
    Attribute {
        node: i64,
        name: String,
        text: String,
    },
    Text {
        node: i64,
        text: String,
    },
    Evaluate {
        text: String,
    },
    Sources,
    Source {
        document: i64,
        script: u64,
    },
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Node {
    pub id: i64,
    pub parent: i64,
    pub name: String,
    pub r#type: String,
    pub attributes: BTreeMap<String, String>,
    #[serde(alias = "data")]
    pub text: String,
    pub display: String,
    pub scrollable: bool,
}

#[derive(Debug, Deserialize)]
pub struct Source {
    pub document: i64,
    pub script: u64,
    pub url: String,
    pub line: u32,
    pub inline: bool,
}

fn scripts<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<Source>, D::Error> {
    let mut sources = Vec::<Source>::deserialize(deserializer)?;
    sources.sort_by(|a, b| (&a.url, a.line).cmp(&(&b.url, b.line)));
    Ok(sources)
}

#[derive(Debug, Default, Deserialize)]
#[serde(from = "String")]
pub struct ScriptText {
    text: String,
    rows: Vec<(usize, usize)>,
}

impl From<String> for ScriptText {
    fn from(text: String) -> Self {
        let mut rows = Vec::new();
        let mut offset = 0;
        for (line, mut rest) in text.split_inclusive('\n').enumerate() {
            rows.push((offset, line + 1));
            while rest.len() > 256 {
                let mut bytes = 256;
                while !rest.is_char_boundary(bytes) {
                    bytes -= 1;
                }
                offset += bytes;
                rest = &rest[bytes..];
                rows.push((offset, 0));
            }
            offset += rest.len();
        }
        Self { text, rows }
    }
}

impl ScriptText {
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn row(&self, index: usize) -> (usize, &str) {
        let (start, line) = self.rows[index];
        let end = self.rows.get(index + 1).map_or(self.text.len(), |r| r.0);
        (line, self.text[start..end].trim_end_matches(['\r', '\n']))
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Message {
    pub level: String,
    pub args: Vec<Value>,
    pub message: String,
    pub file: String,
    pub line: usize,
}

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Overlay {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub name: String,
    pub role: String,
    pub focusable: bool,
    pub top: bool,
}

#[derive(Debug, Deserialize)]
pub struct Request {
    pub id: u64,
    pub url: String,
    pub method: String,
    pub initiator: String,
    pub headers: Vec<(String, String)>,
    pub payload: Option<String>,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Deserialize)]
pub struct Response {
    pub id: u64,
    pub status: u32,
    pub reason: Option<String>,
    pub headers: Vec<(String, String)>,
    pub cache: String,
}

#[derive(Debug, Deserialize)]
pub struct Transfer {
    pub id: u64,
    pub size: u64,
    pub elapsed: i64,
    pub dns: i64,
    pub connect: i64,
    pub wait: i64,
    pub download: i64,
    pub error: Option<String>,
    pub preview: Option<String>,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "phase", rename_all = "lowercase")]
pub enum NetworkEvent {
    Start(Request),
    Headers(Response),
    Finish(Transfer),
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Event {
    Unavailable,
    Reset,
    Tree {
        nodes: Vec<Node>,
    },
    Picked {
        node: i64,
    },
    Hover {
        node: i64,
        value: Overlay,
    },
    Layout {
        node: i64,
        value: Value,
    },
    Styles {
        node: i64,
        value: Value,
    },
    Computed {
        node: i64,
        value: Value,
    },
    Edited,
    Console(Message),
    Network(NetworkEvent),
    Sources {
        #[serde(deserialize_with = "scripts")]
        sources: Vec<Source>,
    },
    Source {
        document: i64,
        script: u64,
        text: ScriptText,
    },
    Error {
        message: String,
    },
}
