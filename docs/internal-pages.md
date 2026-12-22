# Internal pages

Elaris-owned pages (`elaris://settings`, `elaris://history`, …) are native Elaris UI, not web content.
They never create a Ladybird view or process.

## Where things live

| Concern | Location |
| --- | --- |
| Route grammar, page registry, titles, sections | `crates/elaris-session/src/internal.rs` |
| Per-tab page history (Back/Forward) | `src/browser/tab.rs` (`Trail`), `src/browser/navigation.rs` |
| Page renderers and the shared frame | `src/ui/internal/` (`mod.rs` registry, `layout.rs` frame) |
| Shared page widgets (sections, groups, rows, search, empty states) | `src/ui/components/widgets.rs` |
| Page icons | `ui::internal::page_icon`, the one table every tab strip reads |
| Page state and commands | `src/app/*` (`AppState` methods) |

**Why not an `elaris-pages` crate?** Pages render with `AppState`, the theme, the component set and
icons, all of which live in the binary. A crate would first have to move that whole layer. Routing,
the only pure part, already lives in `elaris-session`, where session restore can use it.

## Routes

`elaris://<page>[/<section>][?q=<filter>]`

* A bare address (`elaris://settings`) is the page at its start.
* `<section>` must be one of the page's declared sections; `?q=` is accepted only by pages that
  declare a filter. Anything else, including `elaris:settings` and unknown parameters, is
  **Page Not Found** rather than a silent fallback.
* `InternalRoute::address()` parses back to the same route, so the address bar, session restore and
  deep links share one representation.
* The section and filter live in the tab's route, not in global state. Two Settings tabs can sit on
  different categories, Back/Forward move between them, and a restored session reopens them.
* Typing in a page's filter *replaces* the current route entry (`Browser::replace_internal`) so Back
  does not step through keystrokes.

### Back and Forward across internal pages and websites

A tab remembers the internal pages it has shown (its *trail*) even after it loads a website, and
never copies Ladybird's entries. Back and Forward are composed from two sources (`Tab::sync_history`):

* On an internal page: the trail, plus Forward to the website Back left.
* On a website: Ladybird's own answer, plus Back to the internal page the tab came from once Ladybird
  has no earlier entry. Same-document navigations and redirects stay entirely Ladybird's.

`Browser::go_back` sends `Traverse(-1)` while Ladybird can go back, and returns to the internal page
only at the website's first entry. That closes the view, so Forward loads the page again from its
address rather than restoring Ladybird's session history for that site. A new internal page, or a new
website, replaces what Forward would have returned to.

What is not covered: the back/forward list menu shows website entries only; a restored session keeps
the page a tab was on but not its trail; and tabs opened from a link (popups, Open in New Tab) have no
trail. Only trusted browser calls (`navigate_internal`) ever create internal entries.

## Security and privacy

* Web content cannot reach an internal page: `Browser::navigate`, engine navigation updates, new-tab
  requests and split-view opening all reject every address `InternalRoute::parse` recognises,
  deep links included. `web_content_cannot_reach_internal_pages_…` covers this through the real update
  path. Whether a tab is internal is decided by its `internal` route alone; a web page titled "Settings"
  is still a website.
* Private windows never persist a session (`session_persistence_blocked`), and the Downloads page
  lists only the downloads of the window's own mode (`DownloadList::search(private, …)`).

## Adding a page

1. Declare it in `internal_pages!` (slug, title, whether the address bar shows it, whether it takes
   `?q=`, its sections).
2. Add a renderer in `src/ui/internal/<name>.rs` returning a `PageLayout`.
3. Give it an icon in `page_icon` and register it in `page()` in `src/ui/internal/mod.rs`.
4. Keep state in a small struct on `AppState` and mutate it through named `AppState` methods;
   pages read `PageContext` and never reach for the rest of the app.

A complete small example is `src/ui/internal/about.rs`:

```rust
pub(super) fn view(cx: &mut PageContext) -> PageLayout {
    PageLayout::new("about-scroll", &icons::INFO, col().w_full().gap(theme::PAGE_SECTION_GAP)
        .children(super::settings::about_sections(cx)))
        .description("Version, updates and acknowledgements.")
}
```

`PageLayout` gives the title row, optional description, a pinned toolbar (search/actions), optional
section navigation and a keyed scroll region. Use `widgets::section`, `widgets::group`,
`widgets::message` (empty/error states) and `widgets::search_field` for content; colours and sizes
come from `ui::theme` tokens, never literals.

## Choosing a frame

`page()` registers each page with one of two frames:

- `Frame::Standard(render)` returns a `PageLayout`; the framework adds the title row, description,
  toolbar, section navigation and scroll region. Use it for lists and documents (History,
  Bookmarks, Downloads, Task Manager, About, Privacy).
- `Frame::Custom(render)` returns an `El` and owns its whole layout. Use it when the page is not a
  title-plus-content page: New Tab (a launch surface) and Settings (its own master-detail shell).

`Custom` is a supported choice, not an escape from the framework. A custom page is still routed
through `internal_pages!`, gets its title and icon from the registry, is reachable only from trusted
surfaces, and receives the same `PageContext` (theme, kit, compact flag, overlays). It can reuse the
shared parts: `layout::header`, `widgets::section`, `widgets::group`, `widgets::message`,
`widgets::loading` and the `ui::theme` tokens. The gallery's "Internal pages" section shows them.

## Large lists

Downloads and Bookmarks are virtualised with `virtual_rows`: only the rows in the viewport are
built, so opening and scrolling cost the same at 5,000 entries as at 50 (see
`docs/benchmarks/internal-pages.md`). Both cache their row ids by filter and revision and keep
stable row keys, so selection and scroll position survive a rebuild. Rows outside the window do not
exist for Tab order or assistive technology; keep the focused row inside the window when moving.
History pages through the database instead, because its source is a cursor, not a list in memory.

## Verifying

* Screenshots: `./elaris shots` (or `ELARIS_SETTINGS_SHOTS=dir cargo test settings_screenshots -- --ignored`)
  covers every page in light/dark at wide, narrow and minimum sizes (`page-*`, `visits`, `library`).
* Timing: `cargo test --release internal_page_timing -- --ignored --nocapture`; results are in
  `docs/benchmarks/internal-pages.md`.
