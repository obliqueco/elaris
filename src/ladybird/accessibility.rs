use crate::engine_api::{AccessibilityEvent, AccessibilityNode};
use serde::Deserialize;
#[cfg(any(feature = "ladybird-bridge", test))]
#[derive(Deserialize)]
struct Payload {
    #[serde(default)]
    seq: u64,
    #[serde(default)]
    base: u64,
    #[serde(default)]
    nodes: Vec<AccessibilityNode>,
    #[serde(default)]
    removed: Vec<i64>,
    #[serde(default)]
    focus: i64,
}

#[cfg(any(feature = "ladybird-bridge", test))]
impl AccessibilityEvent {
    /// Reads the bridge's JSON for event value `kind`: 1 a tree, 2 a change, 3 a focus change.
    pub(crate) fn parse(kind: i32, json: &str) -> Option<Self> {
        let payload: Payload = serde_json::from_str(json).ok()?;
        Some(match kind {
            1 => Self::Tree {
                seq: payload.seq,
                nodes: payload.nodes,
            },
            2 => Self::Change {
                base: payload.base,
                seq: payload.seq,
                nodes: payload.nodes,
                removed: payload.removed,
            },
            3 => Self::Focus(payload.focus),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_payloads_parse_into_trees_changes_and_focus() {
        let tree = AccessibilityEvent::parse(
            1,
            r#"{"seq":3,"nodes":[{"id":1,"children":[2],"role":"document","bounds":[0,0,800,600]}]}"#,
        );
        let Some(AccessibilityEvent::Tree { seq: 3, nodes }) = tree else {
            panic!("expected a tree, got {tree:?}");
        };
        assert_eq!(
            (nodes[0].children.as_slice(), nodes[0].bounds),
            (&[2][..], [0, 0, 800, 600])
        );
        assert_eq!(
            AccessibilityEvent::parse(2, r#"{"base":3,"seq":4,"nodes":[],"removed":[2]}"#),
            Some(AccessibilityEvent::Change {
                base: 3,
                seq: 4,
                nodes: Vec::new(),
                removed: vec![2]
            })
        );
        assert_eq!(
            AccessibilityEvent::parse(3, r#"{"focus":7}"#),
            Some(AccessibilityEvent::Focus(7))
        );
        assert_eq!(AccessibilityEvent::parse(9, "{}"), None);
    }
}
