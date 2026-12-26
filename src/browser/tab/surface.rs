// SPDX-License-Identifier: GPL-3.0-only

use std::cell::OnceCell;
use std::ops::{Deref, DerefMut};

use crate::engine::Surface;

#[derive(Debug, Default)]
pub(crate) struct TabSurface(OnceCell<Surface>);

impl TabSurface {
    pub(in crate::browser) fn current(&self) -> Option<&Surface> {
        self.0.get()
    }
}

impl Deref for TabSurface {
    type Target = Surface;

    fn deref(&self) -> &Surface {
        self.0.get_or_init(Surface::default)
    }
}

impl DerefMut for TabSurface {
    fn deref_mut(&mut self) -> &mut Surface {
        self.0.get_or_init(Surface::default);
        self.0.get_mut().unwrap()
    }
}

#[cfg(test)]
impl PartialEq<Surface> for TabSurface {
    fn eq(&self, other: &Surface) -> bool {
        self.current() == Some(other)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::browser::Browser;
    use crate::engine::{Engine, Thumbnail, Update};

    #[test]
    fn polling_an_internal_page_does_not_create_a_frame_surface() {
        let mut browser = Browser::default();
        let id = browser.open_tab("elaris://settings").unwrap();
        browser.poll();
        assert!(browser.tab(id).unwrap().surface.current().is_none());
        browser.navigate(id, "example.com").unwrap();
        let (engine, _fake) = Engine::fake();
        browser.connect(engine);
        assert!(browser.tab(id).unwrap().surface.current().is_some());
    }

    #[test]
    fn reloading_background_tabs_invalidates_only_existing_surfaces() {
        let mut browser = Browser::default();
        let first = browser.open_tab("first.example").unwrap();
        let second = browser.restore_tab("later.example", "Later", true).unwrap();
        let (engine, _fake) = Engine::fake();
        browser.connect(engine);
        browser.reload(second);
        assert!(browser.tab(second).unwrap().surface.current().is_none());

        browser.activate_tab(second);
        browser.activate_tab(first);
        let surface = browser.tab(second).unwrap().surface.clone();
        let pixels = Arc::new(elaris_ui::Pixels::default());
        let thumbnail = Thumbnail {
            source: surface.preview_source.clone(),
            revision: surface.preview_source.revision(),
            pixels: Arc::downgrade(&pixels),
        };
        assert!(thumbnail.get(&surface).is_some());
        browser.reload(second);
        assert!(thumbnail.get(&surface).is_none());

        browser.tab_mut(second).unwrap().close_view(true);
        browser.reload_bypassing_cache(second);
        assert!(browser.tab(second).unwrap().surface.current().is_none());
    }

    #[test]
    fn deferred_and_sleeping_tabs_keep_no_frame_handles_until_shown() {
        let mut browser = Browser::default();
        let first = browser.open_tab("first.example").unwrap();
        let second = browser.restore_tab("later.example", "Later", true).unwrap();
        let (engine, fake) = Engine::fake();
        browser.connect(engine);
        browser.poll();
        let allocated =
            |browser: &Browser, id| browser.tab(id).unwrap().surface.current().is_some();
        assert!(allocated(&browser, first));
        assert!(!allocated(&browser, second));
        browser.activate_tab(second);
        assert!(allocated(&browser, second));
        let old = browser.tab(second).unwrap().surface.clone();
        browser.activate_tab(first);
        browser.tab_mut(second).unwrap().close_view(true);
        let pixels = Arc::new(elaris_ui::Pixels::default());
        let thumbnail = Thumbnail {
            source: old.preview_source.clone(),
            revision: 0,
            pixels: Arc::downgrade(&pixels),
        };
        assert!(thumbnail.get(&old).is_some());
        fake.updates
            .send(Update::Thumbnail(second, thumbnail))
            .unwrap();
        assert!(browser.poll().thumbnails_ready.is_empty());
        assert!(!allocated(&browser, second));
        browser.activate_tab(second);
        assert!(allocated(&browser, second));
        assert_ne!(browser.tab(second).unwrap().surface, old);
    }
}
