# Internal page timing

`cargo test --locked --release internal_page_timing -- --ignored --nocapture` opens each internal
page in a 1280×860 UI-only window (no engine, so no Ladybird process is created) and times three
things: the first frame, a steady frame with nothing changed, and a frame after a change that
rebuilds the view (a new background tab). Medians; Apple silicon, release build.

| Page | First | Steady | After change |
| --- | ---: | ---: | ---: |
| New Tab | 11.5 ms | 21 µs | 0.28 ms |
| Settings | 5.1 ms | 51 µs | 0.39 ms |
| History | 1.7 ms | 25 µs | 0.21 ms |
| About | 5.8 ms | 0.48 ms | 0.23 ms |
| Task Manager | 1.0 ms | 15 µs | 0.14 ms |
| Downloads | 0.9 ms | 14 µs | 0.14 ms |
| Downloads, 5,000 files | 4.2 ms | 55 µs | 1.0 ms |
| Bookmarks | 1.2 ms | 16 µs | 0.15 ms |
| Bookmarks, 5,000 links | 8.4 ms | 0.48 ms | 2.2 ms |

## Finding: Bookmarks with a large collection

Before this work the page built a row for every bookmark. With 5,000 links:

| | First | Steady | After change |
| --- | ---: | ---: | ---: |
| Before | 222 ms | 12.9 ms | 87 ms |
| After (200 rows, "Show more") | 8.4 ms | 0.48 ms | 2.2 ms |

Downloads uses the same cap (100 rows), and History pages through its database.

Not measured: memory per page, and Linux timings.
