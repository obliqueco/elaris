// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::TextEdit;

pub(crate) const DEFAULT_SIZE: [i32; 2] = [400, 800];
pub(crate) const MIN: i32 = 100;
pub(crate) const MAX: i32 = 2048;

struct Drag {
    size: [i32; 2],
    scale: f32,
    available: f32,
}

pub(crate) struct Responsive {
    pub enabled: bool,
    pub size: [i32; 2],
    pub fields: [TextEdit; 2],
    pub zoom: Option<u16>,
    pub density: Option<u8>,
    drag: Option<Drag>,
}

impl Default for Responsive {
    fn default() -> Self {
        Self {
            enabled: false,
            size: DEFAULT_SIZE,
            fields: DEFAULT_SIZE.map(|n| TextEdit::new(n.to_string())),
            zoom: None,
            density: None,
            drag: None,
        }
    }
}

impl Responsive {
    pub fn set_size(&mut self, size: [i32; 2]) {
        self.size = size.map(|n| n.clamp(MIN, MAX));
        for (field, value) in self.fields.iter_mut().zip(self.size) {
            let text = value.to_string();
            if field.text != text {
                field.replace_text(text);
            }
        }
    }

    pub fn commit(&mut self, axis: usize, step: i32) {
        let mut size = self.size;
        let value = self.fields[axis]
            .text
            .trim()
            .parse::<i32>()
            .unwrap_or(size[axis]);
        size[axis] = value.saturating_add(step);
        self.set_size(size);
    }

    pub fn rotate(&mut self) {
        let [width, height] = self.size;
        self.set_size([height, width]);
    }

    pub fn ratio(&self, scale: f32) -> f32 {
        self.density
            .map_or_else(|| scale.round().clamp(1.0, 2.0), f32::from)
    }

    pub fn local_scale(&self, scale: f32) -> f32 {
        self.ratio(scale) / scale
    }

    pub fn viewport(&self, scale: f32, page_zoom: u16) -> (i32, i32, f64) {
        let ratio = self.ratio(scale);
        let [w, h] = self.size.map(|n| n * ratio as i32);
        (w, h, f64::from(ratio) * 100.0 / f64::from(page_zoom))
    }

    pub fn fit(&self, [width, height]: [f32; 2]) -> f32 {
        if let Some(drag) = &self.drag {
            return drag.scale;
        }
        let [w, h] = self.size;
        (width.max(1.0) / w as f32)
            .min(height.max(1.0) / h as f32)
            .min(1.0)
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn begin_drag(&mut self, scale: f32, available: f32) {
        self.drag = Some(Drag {
            size: self.size,
            scale,
            available,
        });
    }

    pub fn resize(&mut self, [dx, dy]: [f32; 2], finished: bool, cancelled: bool) {
        let Some(drag) = &self.drag else {
            return;
        };
        let mut size = drag.size;
        if !cancelled {
            let width = size[0] as f32 * drag.scale;
            let right = width + ((drag.available - width) / 2.0).max(0.0) + dx;
            let width = right - (drag.available - right).max(0.0);
            size[0] = (width / drag.scale).round() as i32;
            size[1] = size[1].saturating_add((dy / drag.scale).round() as i32);
        }
        self.set_size(size);
        if finished {
            self.drag = None;
        }
    }
}
