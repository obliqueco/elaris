//! A grouped sortable collection with mixed-height items, keyboard reordering and edge scrolling.
//! Drag cards between the two columns or use Space/Arrow keys while a card is focused.
//! `cargo run -p elaris-ui-kit --example sortable` opens the window.
use elaris_ui::{AppSpec, Cx, El, col, text};
use elaris_ui_kit::{Kit, SortableGroup, SortableItem, SortableList, SortableMove, SortableState};

struct Card {
    id: String,
    title: String,
    height: f32,
}

struct Board {
    todo: Vec<Card>,
    done: Vec<Card>,
    sortable: SortableState,
}

impl Board {
    fn apply_move(&mut self, movement: SortableMove) {
        let source = if movement.from_group.as_deref() == Some("done") { &mut self.done } else { &mut self.todo };
        let card = source.remove(movement.from_index);
        let destination = if movement.to_group.as_deref() == Some("done") { &mut self.done } else { &mut self.todo };
        destination.insert(movement.to_index, card);
    }
}

fn initial() -> Board {
    let cards = |entries: &[(&str, &str, f32)]| {
        entries.iter().map(|&(id, title, height)| Card { id: id.into(), title: title.into(), height }).collect()
    };
    Board {
        todo: cards(&[
            ("outline", "Outline the release notes", 72.0),
            ("measure", "Measure interrupted motion", 108.0),
        ]),
        done: cards(&[("audit", "Review pointer cancellation", 84.0)]),
        sortable: SortableState::new().activation_threshold(6.0),
    }
}

fn view(board: &Board, _: &mut Cx<Board>) -> El {
    let kit = Kit::neutral(true);
    let group = |id: &str, label: &str, cards: &[Card]| {
        SortableGroup::new(id, label).items(cards.iter().map(|card| {
            let content = col()
                .key(format!("card-{}", card.id))
                .w_full()
                .h(card.height)
                .padding(12.0)
                .radius(9.0)
                .fill(kit.c.layer_01)
                .child(text(card.title.clone()).font(kit.ty.text_small).color(kit.c.text_base));
            SortableItem::new(&card.id, &card.title, content)
        }))
    };
    let list = SortableList::new("board")
        .label("Release tasks")
        .groups([group("todo", "To do", &board.todo), group("done", "Done", &board.done)])
        .gap(8.0)
        .group_gap(16.0)
        .scrollable(true)
        .state(&board.sortable, |board: &mut Board| &mut board.sortable)
        .on_move(|board: &mut Board, movement| board.apply_move(movement))
        .build(&kit);
    col().size(560.0, 480.0).padding(20.0).fill(kit.c.page).child(list)
}

fn main() {
    elaris_ui::run(AppSpec::new("Sortable collection", (560.0, 480.0), initial, view));
}
