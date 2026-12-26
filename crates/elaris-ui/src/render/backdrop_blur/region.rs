use super::{MIPS, SIGMAS, STEP, levels};
use crate::render::{Instance, Kind, Renderer, pass};

/// Planned pyramid geometry for one `KIND_BACKDROP_BLUR` record, shared with `cpu_boot::backdrop`.
#[derive(Clone, Copy, Debug)]
pub(in crate::render) struct Plan {
    /// The up chain starts at this level (at least 1), mixing `share` of it with the finer level.
    pub levels: usize,
    pub share: f32,
    /// Window device pixels blurred: the rect plus the blur's reach, inside the viewport.
    pub region: [f32; 4],
    /// The pyramid's window origin, aligned to a texel of level `levels`.
    pub origin: [f32; 2],
    /// Minimum level-0 pyramid size in half-resolution texels (a positive multiple of `STEP`).
    pub size: [u32; 2],
}

/// Plans one backdrop blur record's region, aligned origin, start level and minimum pyramid size,
/// or returns `None` when its region is empty.
pub(in crate::render) fn plan_region(i: &Instance, viewport: (u32, u32)) -> Option<Plan> {
    let (r, c) = (i.rect, i.clip);
    let v = [viewport.0 as f32, viewport.1 as f32];
    if (0..2).any(|k| r[k].max(c[k]).max(0.0) >= (r[k] + r[k + 2]).min(c[k + 2]).min(v[k])) {
        return None;
    }
    let sigma = i.params[0];
    let (n, share) = levels(sigma, MIPS as usize - 1);
    let reach = sigma.min(SIGMAS[n]) * 3.0 + 2.0;
    let region = [
        (i.rect[0] - reach).max(0.0),
        (i.rect[1] - reach).max(0.0),
        (i.rect[0] + i.rect[2] + reach).min(v[0]),
        (i.rect[1] + i.rect[3] + reach).min(v[1]),
    ];
    if region[2] <= region[0] || region[3] <= region[1] { return None; }
    // On level n's texel grid, so the blur stays put while content scrolls under it.
    let align = (2u32 << n) as f32;
    let origin = [(region[0] / align).floor() * align, (region[1] / align).floor() * align];
    let size = [0, 1].map(|k| ((((region[k + 2] - origin[k]) / 2.0).ceil() as u32).next_multiple_of(STEP)).max(STEP));
    Some(Plan { levels: n, share, region, origin, size })
}

/// Inclusive-start, exclusive-end texel bounds `(x0, y0, x1, y1)` of pyramid level `m` covering
/// `region` plus two texels on each side (the reach of its taps into the next level), clamped to
/// the level's dimensions.
pub(in crate::render) fn level_scissor(region: [f32; 4], origin: [f32; 2], pyramid: [u32; 2], m: usize) -> (u32, u32, u32, u32) {
    let k = (2u32 << m) as f32;
    let (w, h) = ((pyramid[0] >> m).max(1), (pyramid[1] >> m).max(1));
    let x = (((region[0] - origin[0]) / k).floor() as u32).saturating_sub(2).min(w - 1);
    let y = (((region[1] - origin[1]) / k).floor() as u32).saturating_sub(2).min(h - 1);
    let r = (((region[2] - origin[0]) / k).ceil() as u32 + 2).min(w);
    let b = (((region[3] - origin[1]) / k).ceil() as u32 + 2).min(h);
    (x, y, r.max(x + 1), b.max(y + 1))
}

impl Renderer {
    pub(in crate::render) fn backdrop_frame(&self, viewport: (u32, u32)) -> Option<([u32; 2], [u32; 2])> {
        let mut corner = [viewport.0, viewport.1];
        let mut need = [0u32; 2];
        for (_, i) in &self.effects {
            if i.kind() != Some(Kind::BackdropBlur) {
                if i.params[0] != 0.0 { return Some(([0, 0], [viewport.0.max(1), viewport.1.max(1)])); }
                continue;
            }
            let Some(plan) = plan_region(i, viewport) else { continue };
            for axis in 0..2 {
                let start = plan.region[axis] as u32;
                let end = plan.region[axis + 2].ceil() as u32;
                corner[axis] = corner[axis].min(start);
                need[axis] = need[axis].max(end.saturating_sub(start));
            }
        }
        if need.contains(&0) { return None; }
        let need = need.map(|v| v.next_multiple_of(pass::BACKDROP_STEP));
        let held = self.backdrops.iter().find(|bd| bd.format == self.format).map(|bd| [bd.texture.width(), bd.texture.height()]);
        let size = match held {
            Some(have) if have[0] >= need[0] && have[1] >= need[1] && !oversized(have, need) => have,
            _ => need,
        };
        Some((corner, size))
    }
}

impl pass::Backdrop {
    pub(in crate::render) fn blur_origin(&self, region: [f32; 4]) -> [u32; 2] {
        let size = [self.texture.width(), self.texture.height()];
        [0, 1].map(|axis| {
            if region[axis + 2] <= (self.origin[axis] + size[axis]) as f32 { self.origin[axis] }
            else { region[axis] as u32 }
        })
    }
}

pub(super) fn oversized(have: [u32; 2], need: [u32; 2]) -> bool {
    let area = |size: [u32; 2]| u64::from(size[0]) * u64::from(size[1]);
    area(have) > 4 * area(need)
}
