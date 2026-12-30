// SPDX-License-Identifier: GPL-3.0-only

//! The extensions pinned to the toolbar, in toolbar order. A pin keeps the extension's name too,
//! because the toolbar names its buttons before the engine has listed what is installed.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedExtension {
    pub id: String,
    pub name: String,
    pub address_bar: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PinnedExtensions(Vec<PinnedExtension>);

impl PinnedExtensions {
    pub fn new(pins: impl IntoIterator<Item = PinnedExtension>) -> Self {
        let mut pinned = Self::default();
        for pin in pins {
            if !pinned.is_pinned(&pin.id) {
                pinned.0.push(pin);
            }
        }
        pinned
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &PinnedExtension> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn retain(&mut self, keep: impl FnMut(&PinnedExtension) -> bool) {
        self.0.retain(keep);
    }

    pub fn is_pinned(&self, id: &str) -> bool {
        self.0.iter().any(|pin| pin.id == id)
    }

    pub fn in_address_bar(&self, id: &str) -> bool {
        self.0.iter().any(|pin| pin.id == id && pin.address_bar)
    }

    pub fn set_address_pin(&mut self, id: &str, name: &str, pinned: bool) -> bool {
        if self.in_address_bar(id) == pinned {
            return false;
        }
        self.set_pinned(id, name, false);
        if pinned {
            self.0.push(PinnedExtension {
                id: id.to_owned(),
                name: name.to_owned(),
                address_bar: true,
            });
        }
        true
    }

    /// Pins or unpins `id`. A new pin goes last. Returns whether anything changed.
    pub fn set_pinned(&mut self, id: &str, name: &str, pinned: bool) -> bool {
        if pinned {
            if self.0.iter().any(|pin| pin.id == id && !pin.address_bar) {
                return false;
            }
            self.0.retain(|pin| pin.id != id);
            self.0.push(PinnedExtension {
                id: id.to_owned(),
                name: name.to_owned(),
                address_bar: false,
            });
        } else {
            if !self.is_pinned(id) {
                return false;
            }
            self.0.retain(|pin| pin.id != id);
        }
        true
    }

    /// Moves `id` to `index`, counted after it is taken out and clamped to the end.
    pub fn move_to(&mut self, id: &str, index: usize) -> bool {
        let Some(from) = self.0.iter().position(|pin| pin.id == id) else {
            return false;
        };
        let pin = self.0.remove(from);
        let to = index.min(self.0.len());
        self.0.insert(to, pin);
        to != from
    }

    /// Drops the pins of extensions that `installed` says are gone and refreshes the names of
    /// the rest. Returns whether anything changed.
    pub fn sync<'a>(
        &mut self,
        installed: impl Iterator<Item = (&'a str, &'a str)> + Clone,
    ) -> bool {
        let before = self.0.clone();
        self.0
            .retain(|pin| installed.clone().any(|(id, _)| id == pin.id));
        for pin in &mut self.0 {
            if let Some((_, name)) = installed.clone().find(|(id, _)| *id == pin.id) {
                name.clone_into(&mut pin.name);
            }
        }
        self.0 != before
    }

    /// Entries in the order a menu lists them: the pinned ones in toolbar order, then the rest by
    /// name. Each id appears once.
    pub fn menu_order<E>(
        &self,
        entries: Vec<E>,
        id: impl Fn(&E) -> &str,
        name: impl Fn(&E) -> &str,
    ) -> Vec<E> {
        let mut seen = std::collections::BTreeSet::new();
        let mut pinned = Vec::new();
        let mut rest = Vec::new();
        for entry in entries {
            if !seen.insert(id(&entry).to_owned()) {
                continue;
            }
            match self.0.iter().position(|pin| pin.id == id(&entry)) {
                Some(position) => pinned.push((position, entry)),
                None => rest.push(entry),
            }
        }
        pinned.sort_by_key(|(position, _)| *position);
        rest.sort_by_key(|entry| name(entry).to_lowercase());
        pinned
            .into_iter()
            .map(|(_, entry)| entry)
            .chain(rest)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pins(ids: &[&str]) -> PinnedExtensions {
        PinnedExtensions::new(ids.iter().map(|id| PinnedExtension {
            id: (*id).into(),
            name: id.to_uppercase(),
            address_bar: false,
        }))
    }

    fn ids(pins: &PinnedExtensions) -> Vec<&str> {
        pins.iter().map(|pin| pin.id.as_str()).collect()
    }

    #[test]
    fn pinning_appends_and_unpinning_removes() {
        let mut pinned = pins(&["a", "b"]);
        assert!(pinned.set_pinned("c", "C", true));
        assert!(pinned.set_pinned("a", "A", false));
        assert_eq!(ids(&pinned), ["b", "c"]);
        assert!(!pinned.set_pinned("c", "C", true));
        assert!(!pinned.set_pinned("zz", "Z", false));
    }

    #[test]
    fn moving_a_toolbar_pin_to_the_address_bar_keeps_one_button() {
        let mut pinned = pins(&["a", "b"]);
        assert!(pinned.set_address_pin("a", "A", true));
        assert_eq!(ids(&pinned), ["b", "a"]);
        assert!(pinned.in_address_bar("a"));
        assert!(!pinned.set_address_pin("a", "A", true));
        assert!(pinned.set_pinned("a", "A", true));
        assert!(pinned.is_pinned("a") && !pinned.in_address_bar("a"));
        assert!(!pinned.set_pinned("a", "A", true));
        assert!(pinned.set_address_pin("a", "A", true));
        assert!(!pinned.set_address_pin("b", "B", false));
        assert!(pinned.set_address_pin("a", "A", false));
        assert_eq!(ids(&pinned), ["b"]);
    }

    #[test]
    fn a_pin_saved_twice_counts_once() {
        assert_eq!(ids(&pins(&["a", "b", "a"])), ["a", "b"]);
    }

    #[test]
    fn move_reorders_and_clamps() {
        let mut pinned = pins(&["a", "b", "c"]);
        assert!(pinned.move_to("c", 0));
        assert!(pinned.move_to("a", 99));
        assert_eq!(ids(&pinned), ["c", "b", "a"]);
        assert!(!pinned.move_to("a", 99));
        assert!(!pinned.move_to("missing", 0));
    }

    #[test]
    fn sync_drops_removed_extensions_and_renames_the_rest() {
        let mut pinned = pins(&["a", "b"]);
        let installed = [("b", "Bravo")];
        assert!(pinned.sync(installed.iter().copied()));
        assert_eq!(ids(&pinned), ["b"]);
        assert_eq!(pinned.iter().next().unwrap().name, "Bravo");
        assert!(!pinned.sync(installed.iter().copied()));
    }

    #[test]
    fn menu_lists_pins_first_then_the_rest_by_name_each_once() {
        let entries = vec![
            ("c", "Charlie"),
            ("a", "alpha"),
            ("b", "Bravo"),
            ("a", "Alpha copy"),
        ];
        let order = |pinned: &PinnedExtensions| -> Vec<&str> {
            pinned
                .menu_order(entries.clone(), |e| e.0, |e| e.1)
                .into_iter()
                .map(|e| e.0)
                .collect()
        };
        assert_eq!(order(&pins(&[])), ["a", "b", "c"]);
        assert_eq!(order(&pins(&["c", "zz"])), ["c", "a", "b"]);
        assert_eq!(order(&pins(&["b", "a"])), ["b", "a", "c"]);
    }
}
