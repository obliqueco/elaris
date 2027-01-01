//! Scroll-translated reuse for `PaintKeep`: a clean subtree whose inherited state changed
//! only by a rigid scroll offset copies its last paint (shifting its instances, hits, drawn
//! rects, inherited scratch and sticky frames) instead of walking and painting its descendants.
//! An inherited clip or rounded mask may have moved too, if each edge moved with the subtree or
//! stayed clear of it (see `still_edges`); out of sight, a subtree with clips of its own must be
//! clear of the whole clip above. Layers the subtree opens move along (see `shift_layer_ok`).

use std::hash::Hasher;

use crate::render::{KIND_LAYER, KIND_LAYER_END};

use super::content::clip::trim_round_mask;
use super::*;

pub(super) const ANY_SEEN: u8 = 1 << 0;
pub(super) const SHIFT_VIS: u8 = 1 << 1;
pub(super) const SHIFT_OFF: u8 = 1 << 2;
pub(super) const INNER_CLIP: u8 = 1 << 3;
pub(super) const INNER_HOVER: u8 = 1 << 4;
/// Holds a hit that a clip inside cuts, an element whose clip is a pixel from hiding or showing
/// it, or cut text a pixel from a rounded corner. A clip moves by whole pixels and what it cuts may
/// not, so parts of a pixel change each.
pub(super) const CLIP_NEAR: u8 = 1 << 5;
pub(super) const HAS_HIT: u8 = 1 << 6;
/// Its hover group hides something in this subtree: where the group ends clips where that hits.
pub(super) const INNER_GROUP_HIDDEN: u8 = 1 << 7;

const EMPTY_BOUNDS: [f32; 4] = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];

/// Per-node metadata recorded alongside `PaintRec` to decide and execute scroll-translated reuse.
#[derive(Clone, Copy)]
pub(super) struct ShiftRec {
    /// Hash of `Inh` without `dx`, `dy` and `snap.rigid`.
    pub(super) inh_base: u64,
    /// Inherited `[dx, dy, snap.rigid[0], snap.rigid[1]]` entering this node.
    pub(super) origin: [f32; 4],
    /// Conservative device-pixel bounds covering every node, shadow, outline, instance and text
    /// band in this subtree (used to keep a visible subtree strictly inside its clip/fade).
    pub(super) bounds: [f32; 4],
    /// Tighter device-pixel bounds of `screen_r ± m` across this subtree (matching `build`'s
    /// visibility and pixel-snap cull tests, used to keep an offscreen subtree wholly offscreen).
    pub(super) cull: [f32; 4],
    pub(super) flags: u8,
}

impl Default for ShiftRec {
    fn default() -> Self {
        Self {
            inh_base: 0,
            origin: [0.0; 4],
            bounds: EMPTY_BOUNDS,
            cull: EMPTY_BOUNDS,
            flags: 0,
        }
    }
}

/// Local paint-loop facts for node `i` passed into `keep_painted`.
#[derive(Clone, Copy)]
pub(in crate::runtime) struct ShiftNode {
    pub(in crate::runtime) screen_r: [f32; 4],
    pub(in crate::runtime) r: [f32; 4],
    pub(in crate::runtime) rect_pt: [f32; 4],
    pub(in crate::runtime) m: f32,
    pub(in crate::runtime) visible: bool,
    pub(in crate::runtime) can_snap: bool,
    pub(in crate::runtime) gliding: bool,
    pub(in crate::runtime) isolate: bool,
    pub(in crate::runtime) unmasked: bool,
    pub(in crate::runtime) hover_owner: bool,
    pub(in crate::runtime) group_hidden: bool,
    /// Cut text a pixel or less from needing a layer of its own under a rounded clip, or from no
    /// longer needing it.
    pub(in crate::runtime) text_near_corner: bool,
}

type RoundClip = Option<([f32; 4], [f32; 4])>;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum ShiftMode {
    Offscreen,
    Visible,
}

#[derive(Clone, Copy)]
pub(super) struct ShiftPlan {
    pub(super) mode: ShiftMode,
    pub(super) ddx: f32,
    pub(super) ddy: f32,
    pub(super) ddx_px: f32,
    pub(super) ddy_px: f32,
    pub(super) shift_x: f32,
    pub(super) shift_y: f32,
    /// The clips the subtree inherits now, and those it was last painted under.
    pub(super) outer_clip: [f32; 4],
    pub(super) outer_paint_clip: [f32; 4],
    pub(super) was_clip: [f32; 4],
    pub(super) was_paint_clip: [f32; 4],
    pub(super) outer_group_rect: [f32; 4],
    pub(super) group_rect_moved: bool,
    pub(super) outer_rounded: RoundClip,
    pub(super) was_rounded: RoundClip,
    pub(super) inh_base: u64,
    pub(super) inh_full: u64,
    pub(super) flags: u8,
}

#[inline(always)]
pub(super) fn union_bounds(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

#[inline(always)]
pub(in crate::runtime::paint) fn is_pow2_scale(s: f32) -> bool {
    s == 1.0 || s == 2.0 || s == 4.0
}

#[inline(always)]
pub(in crate::runtime) fn inh_key_from_base(base: u64, origin: [f32; 4], group_rect: [f32; 4]) -> u64 {
    let mut h = elaris_ui_motion::Fx::default();
    h.write_u64(base);
    bits(&mut h, &origin);
    bits(&mut h, &group_rect);
    h.finish()
}

/// Populates `ShiftRec` for node `i` after it painted itself.
pub(super) fn note_painted(rt: &mut RuntimeCore, i: usize, info: ShiftNode) {
    let s = rt.env.scale;
    let n = &rt.tree.nodes[i];
    let cull = [
        info.screen_r[0] - info.m,
        info.screen_r[1] - info.m,
        info.screen_r[2] + info.m,
        info.screen_r[3] + info.m,
    ];
    let mut bounds = union_bounds(
        cull,
        [info.r[0].min(info.r[2]), info.r[1].min(info.r[3]), info.r[0].max(info.r[2]), info.r[1].max(info.r[3])],
    );
    bounds = union_bounds(bounds, info.rect_pt.map(|v| v * s));

    // A hidden hover owner, a button its row's group shows on hover, may still be copied: only
    // `group_hidden` clips a group or hit rect to the one around it (`build/finish.rs`), and
    // `plan` turns those down unless that rect moves along.
    let common_ok = n.vis.cutouts.is_empty()
        && info.unmasked
        && !n.collapsing
        && n.vis.clip.is_none_or(|f| f == [0.0; 4])
        && n.vis.cold.get().is_none_or(|c| c.paint_contain.is_none());

    let mut shift_vis = common_ok
        && info.can_snap
        && !info.gliding
        && (!info.isolate || info.visible)
        && n.vis.grid.is_none()
        && !n.cold.get().is_some_and(|c| c.help_open)
        && !matches!(n.text_layout.as_ref(), Some(TextLayout::Paragraphs(p)) if p.waiting())
        && !n.vis_flags.hit();
    let shift_off = common_ok;

    if info.visible
        && let (Some(spec), Some(laid)) = (&n.text, &n.text_layout)
    {
        let em = spec.spans.iter().filter_map(|sp| sp.size).fold(spec.style.size.max(spec.style.line_px()), f32::max);
        let pad = 2.0 * em * s + 2.0 + spec.effect_bleed_pt() * s;
        let flow = laid.view();
        let full_w = flow.full_width();
        let full_h = text_height(spec, flow, s);
        let tb = [
            info.r[0].min(info.r[2] - full_w) - pad,
            info.r[1].min(info.r[3] - full_h) - pad,
            info.r[2].max(info.r[0] + full_w) + pad,
            info.r[3].max(info.r[1] + full_h) + pad,
        ];
        bounds = union_bounds(bounds, tb);
    }

    let start = rt.paint.keep.recs[i].inst[0] as usize;
    for q in &rt.instances[start..] {
        if q.params[1] == KIND_LAYER && !shift_layer_ok(q) {
            shift_vis = false;
        }
        bounds = union_bounds(bounds, reach(q));
    }

    let inner_clip = n.vis.clip.is_some()
        || n.vis.clip_radius.is_some()
        || n.elided.is_some()
        || n.text.as_ref().is_some_and(|t| t.truncate || t.truncate_fade || t.cold.live.is_some())
        || n.input.as_ref().is_some_and(|i| i.single_line);
    let mut flags = 0u8;
    if info.visible { flags |= ANY_SEEN; }
    if shift_vis { flags |= SHIFT_VIS; }
    if shift_off { flags |= SHIFT_OFF; }
    if inner_clip { flags |= INNER_CLIP; }
    if info.hover_owner { flags |= INNER_HOVER; }
    if info.group_hidden { flags |= INNER_GROUP_HIDDEN; }
    if n.parent.is_some_and(|p| {
        let above = &rt.paint.inh_scratch[p];
        let clip = intersect(above.clip, above.paint_clip);
        (0..2).any(|axis| (cull[axis] - clip[axis + 2]).abs() <= 1.0 || (cull[axis + 2] - clip[axis]).abs() <= 1.0)
    }) || info.text_near_corner {
        // Snapped and unsnapped edges meet in where its ink can be, and a copy moves only the
        // first by whole pixels.
        flags |= CLIP_NEAR;
    }

    let sr = &mut rt.paint.keep.shift[i];
    sr.bounds = bounds;
    sr.cull = cull;
    sr.flags = flags;
}

/// Whether the layer that marker `q` opens looks the same wherever it moves: upright, with no hole
/// and no blur, which would spread what it holds, and neither cached nor shaded.
fn shift_layer_ok(q: &Instance) -> bool {
    q.params[2] == 0.0 && q.params[3] == 0.0 && q.border[1] == 0.0 && q.radii == [0.0; 4]
}

/// Where instance `q` can draw: its rect padded 2 px (a shadow by its blur), and whatever its
/// softness, an effect's bleed or a turned glyph reach past that (`Instance::damage_quad_bounds`).
pub(super) fn reach(q: &Instance) -> [f32; 4] {
    let pad = if q.params[1] == KIND_SHADOW { q.params[2] * 3.0 + 2.0 } else { 2.0 };
    let padded = [q.rect[0] - pad, q.rect[1] - pad, q.rect[0] + q.rect[2] + pad, q.rect[1] + q.rect[3] + pad];
    q.damage_quad_bounds().map_or(padded, |(x0, y0, x1, y1)| union_bounds(padded, [x0, y0, x1, y1]))
}

/// Folds closed child `r`'s shift metadata into its parent `p`.
pub(super) fn fold_into_parent(nodes: &[Node], shift: &mut [ShiftRec], rec: PaintRec, r: usize, p: usize) {
    let own_hit = rec.hits[1] > rec.hits[0]
        || rec.wheel[1] > rec.wheel[0]
        || rec.help[1] > rec.help[0]
        || rec.drop[1] > rec.drop[0];
    if own_hit {
        shift[r].flags |= HAS_HIT;
    }
    let child = shift[r];
    let parent = &mut shift[p];
    parent.bounds = union_bounds(parent.bounds, child.bounds);
    parent.cull = union_bounds(parent.cull, child.cull);
    parent.flags |= child.flags & (ANY_SEEN | INNER_CLIP | INNER_HOVER | CLIP_NEAR | HAS_HIT);
    // What cuts a hidden node is the closest group above it, which moves with it if copied too.
    if !(nodes[p].vis.tracks_hover_paint() || nodes[p].vis_flags.hover_group()) {
        parent.flags |= child.flags & INNER_GROUP_HIDDEN;
    }
    if (nodes[p].vis.clip.is_some() || nodes[p].vis.clip_radius.is_some()) && (child.flags & HAS_HIT) != 0 {
        parent.flags |= CLIP_NEAR;
    }
    parent.flags &= child.flags | !(SHIFT_VIS | SHIFT_OFF);
}

/// How `clips` a subtree inherits changed as it moved `by`, each as (was, now). An edge that moved
/// with the subtree cuts it as it did. One that stayed has to be clear of it, so those are cut
/// from `area`, which is returned. None when one did neither, and the subtree must paint.
fn still_edges(by: [f32; 2], clips: [([f32; 4], [f32; 4]); 2], round: (RoundClip, RoundClip), mut area: [f32; 4]) -> Option<[f32; 4]> {
    let moved = |rect: [f32; 4]| [rect[0] + by[0], rect[1] + by[1], rect[2] + by[0], rect[3] + by[1]];
    for (was, now) in clips {
        let with_it = moved(was);
        for edge in 0..4 {
            if now[edge] == was[edge] {
                area[edge] = if edge < 2 { area[edge].max(now[edge]) } else { area[edge].min(now[edge]) };
            } else if now[edge] != with_it[edge] {
                return None;
            }
        }
    }
    // Rounded corners are packed with the clip they round, so the two move as one.
    let (was, now) = round;
    let as_one = was == now || (now.is_some() && now == was.map(|(mask, radii)| (moved(mask), radii)));
    as_one.then_some(area)
}

/// Decides whether clean subtree `i` (previously at `o`) can be reused by shifting its last
/// paint by the rigid scroll delta in `pinh`.
pub(super) fn plan(
    rt: &RuntimeCore,
    i: usize,
    o: usize,
    pinh: &Inh,
    pcold: &InhCold,
    inh_full: u64,
    inh_base: u64,
) -> Option<ShiftPlan> {
    let k = &rt.paint.keep;
    let r = k.prev[o];
    let sr = k.prev_shift[o];
    if r.overlay[0] != r.overlay[1] {
        return None;
    }
    // A clip above that scrolls too, such as a card's, may have moved, but nothing else.
    let (mut was_clip, mut was_paint_clip, mut was_rounded) = (pinh.clip, pinh.paint_clip, pcold.rounded);
    if sr.inh_base != inh_base {
        let above = k.inh[o - (i - rt.tree.nodes[i].parent?)];
        let (mut inh, mut cold) = (*pinh, *pcold);
        (inh.clip, inh.paint_clip) = (above.clip, above.paint_clip);
        cold.rounded = above.cold.checked_sub(1).and_then(|c| k.inh_cold[c as usize].rounded);
        let is_default = cold == InhCold::DEFAULT;
        if inh_keys_for(&rt.tree.nodes, rt.tree.has_sticky, &rt.scroll.sticky_frame, i, &inh, &cold, is_default).1 != sr.inh_base {
            return None;
        }
        (was_clip, was_paint_clip, was_rounded) = (inh.clip, inh.paint_clip, cold.rounded);
    }
    let (mut vis_clip, mut rounded) = (pinh.paint_clip, pcold.rounded);
    trim_round_mask(&mut vis_clip, &mut rounded, true);
    trim_round_mask(&mut was_paint_clip, &mut was_rounded, true);
    let clips_moved = was_clip != pinh.clip || was_paint_clip != vis_clip || was_rounded != rounded;
    if pinh.scale != 1.0
        || pcold.anchor != pcold.anchor_to
        || pinh.turn != 0
        || pinh.in_cache()
        || pinh.skip_paint()
        || pinh.anchor_hidden()
        || pcold.snap_layer != 0
        || pcold.cover != [0.0; 2]
        || pcold.press_off_by != [0.0; 2]
        || pcold.snap_parent.is_some_and(|p| p.left_moving())
    {
        return None;
    }
    if rt.tree.has_sticky && rt.scroll.holding() {
        return None;
    }
    let ddx = pinh.dx - sr.origin[0];
    let ddy = pinh.dy - sr.origin[1];
    if (ddx == 0.0 && ddy == 0.0) || !ddx.is_finite() || !ddy.is_finite() {
        return None;
    }
    if (pinh.rigid[0] - sr.origin[2]) != ddx || (pinh.rigid[1] - sr.origin[3]) != ddy {
        return None;
    }
    let old_group_rect = rt.tree.nodes[i].parent.map_or(inh::DEFAULT_GROUP_RECT, |p| {
        let po = o - (i - p);
        k.inh[po].cold.checked_sub(1).map_or(inh::DEFAULT_GROUP_RECT, |c| k.inh_cold[c as usize].group_rect)
    });
    // Without a group around it the rect is infinite, which moves along with anything.
    let group_rect_rigid =
        pcold.group_rect == [old_group_rect[0] + ddx, old_group_rect[1] + ddy, old_group_rect[2] + ddx, old_group_rect[3] + ddy];
    let group_rect_moved = if pcold.group_rect == old_group_rect {
        false
    } else if group_rect_rigid {
        true
    } else {
        return None;
    };
    // What a group hides hits only inside it, so that part grows or shrinks when the group stays put.
    if !group_rect_rigid && (pcold.group_hidden || (sr.flags & INNER_GROUP_HIDDEN) != 0) {
        return None;
    }
    let s = rt.env.scale;
    // Scroll offsets (`st.drawn`, `st.drawn_x`) and virtual-window origins (`row_dy[ci]`) sit on
    // the 1/64 px grid; continuous spring `row_dy` shifts do not and must paint fresh so
    // `grid(p.rect + dy)` stays bit-exact.
    if grid(pinh.dx, s) != pinh.dx
        || grid(pinh.dy, s) != pinh.dy
        || grid(sr.origin[0], s) != sr.origin[0]
        || grid(sr.origin[1], s) != sr.origin[1]
    {
        return None;
    }
    let max_mag = if is_pow2_scale(s) { 65536.0 } else { 8192.0 };
    if pinh.dx.abs() >= max_mag || pinh.dy.abs() >= max_mag
        || sr.origin[0].abs() >= max_mag || sr.origin[1].abs() >= max_mag
        || pinh.rigid[0].abs() >= max_mag || pinh.rigid[1].abs() >= max_mag
        || sr.origin[2].abs() >= max_mag || sr.origin[3].abs() >= max_mag
    {
        return None;
    }
    let (ddx_px, ddy_px) = (ddx * s, ddy * s);
    let shift_x = (pinh.rigid[0] * s + 0.5).floor() - (sr.origin[2] * s + 0.5).floor();
    let shift_y = (pinh.rigid[1] * s + pcold.snap_phase + 0.5).floor()
        - (sr.origin[3] * s + pcold.snap_phase + 0.5).floor();

    // Avoid crossing 0 on a moving axis so `f32::round` half-quantum sign flips cannot occur.
    if ddy != 0.0 && !((sr.cull[1] > 0.0 && sr.cull[1] + ddy_px > 0.0) || (sr.cull[3] < 0.0 && sr.cull[3] + ddy_px < 0.0)) {
        return None;
    }
    if ddx != 0.0 && !((sr.cull[0] > 0.0 && sr.cull[0] + ddx_px > 0.0) || (sr.cull[2] < 0.0 && sr.cull[2] + ddx_px < 0.0)) {
        return None;
    }

    let vp = k.vp;
    let pad = 3.0;
    let mode = if (sr.flags & ANY_SEEN) == 0 {
        if (sr.flags & SHIFT_OFF) == 0
            || r.inst[0] != r.inst[1]
            || r.images[0] != r.images[1]
            || r.hits[0] != r.hits[1]
            || r.wheel[0] != r.wheel[1]
            || r.help[0] != r.help[1]
            || r.drop[0] != r.drop[1]
        {
            return None;
        }
        let clip_has_area = vis_clip[2] > vis_clip[0] && vis_clip[3] > vis_clip[1];
        let now = [sr.cull[0] + ddx_px, sr.cull[1] + ddy_px, sr.cull[2] + ddx_px, sr.cull[3] + ddy_px];
        // Clear of the whole clip, and not only the window, clips inside it are empty and have no
        // rounded masks, before and after. One that isn't may have masks only a paint can tell.
        let apart = |clip: [f32; 4], area: [f32; 4]| {
            (0..2).any(|axis| area[axis + 2] < clip[axis] - pad || area[axis] > clip[axis + 2] + pad)
        };
        let clear = |clip: [f32; 4], area| clip[2] <= clip[0] || clip[3] <= clip[1] || apart(clip, area);
        if (sr.flags & INNER_CLIP) != 0 && !(clear(was_paint_clip, sr.cull) && clear(vis_clip, now)) {
            return None;
        }
        if was_rounded.is_some() != rounded.is_some() {
            return None;
        }
        if clip_has_area {
            let v = [vis_clip[0].max(vp[0]), vis_clip[1].max(vp[1]), vis_clip[2].min(vp[2]), vis_clip[3].min(vp[3])];
            if !apart(v, now) {
                return None;
            }
        }
        ShiftMode::Offscreen
    } else {
        if (sr.flags & SHIFT_VIS) == 0 {
            return None;
        }
        // Under a rounded clip that a straight one cuts, each element that draws opens a layer the
        // straight one clips. The rounded one clips what that layer holds, and doesn't move along.
        let cut = |clip: [f32; 4], round: RoundClip| round.is_some_and(|(mask, _)| intersect(clip, mask) != mask);
        if cut(was_paint_clip, was_rounded) || cut(vis_clip, rounded) {
            return None;
        }
        if (sr.flags & CLIP_NEAR) != 0 && (shift_x != ddx_px || shift_y != ddy_px) {
            return None;
        }
        // `safe` keeps the entire shifted subtree clear of inherited soft-edge fades (where
        // `pack_fade` clamps offset to 1.0 identically before and after the shift) and of an
        // inherited rounded clip's corners, so clips inside move as they are.
        let mut safe = still_edges(
            [shift_x, shift_y],
            [(was_clip, pinh.clip), (was_paint_clip, vis_clip)],
            (was_rounded, rounded),
            vp,
        )?;
        if clips_moved {
            if pcold.paint_fade != [0.0; 4] || pcold.fade != [0.0; 4] {
                return None;
            }
            // A clip lands on whole pixels, which the hits it cuts may not have moved by.
            let has_hit = r.hits[0] != r.hits[1] || r.wheel[0] != r.wheel[1] || r.help[0] != r.help[1] || r.drop[0] != r.drop[1];
            let cut = |axis: usize| sr.bounds[axis] < was_clip[axis] + pad || sr.bounds[axis + 2] > was_clip[axis + 2] - pad;
            if has_hit && ((shift_x != ddx_px && cut(0)) || (shift_y != ddy_px && cut(1))) {
                return None;
            }
        }
        // Keep clear of inherited soft-edge fades on both paint and hit channels.
        for (fade, origin) in [(pcold.paint_fade, pcold.paint_fade_origin), (pcold.fade, pcold.fade_origin)] {
            let w = fade.map(soft_edges::fade_extent);
            if w[0] > 0.0 { safe[0] = safe[0].max(origin[0] + w[0]); }
            if w[1] > 0.0 { safe[1] = safe[1].max(origin[1] + w[1]); }
            if w[2] > 0.0 { safe[2] = safe[2].min(origin[2] - w[2]); }
            if w[3] > 0.0 { safe[3] = safe[3].min(origin[3] - w[3]); }
        }
        if rounded == was_rounded && let Some((mask, radii)) = rounded {
            let e = radii.map(crate::render::corner_extent);
            if ddx != 0.0 {
                safe[0] = safe[0].max(mask[0] + e[0].max(e[3]));
                safe[2] = safe[2].min(mask[2] - e[1].max(e[2]));
            }
            if ddy != 0.0 {
                safe[1] = safe[1].max(mask[1] + e[0].max(e[1]));
                safe[3] = safe[3].min(mask[3] - e[2].max(e[3]));
            }
        }
        if ddy != 0.0 {
            let lo = safe[1] + pad;
            let hi = safe[3] - pad;
            if sr.bounds[1] < lo || sr.bounds[3] > hi
                || sr.bounds[1] + ddy_px.min(shift_y) < lo
                || sr.bounds[3] + ddy_px.max(shift_y) > hi
            {
                return None;
            }
        }
        if ddx != 0.0 {
            let lo = safe[0] + pad;
            let hi = safe[2] - pad;
            if sr.bounds[0] < lo || sr.bounds[2] > hi
                || sr.bounds[0] + ddx_px.min(shift_x) < lo
                || sr.bounds[2] + ddx_px.max(shift_x) > hi
            {
                return None;
            }
        }
        ShiftMode::Visible
    };

    Some(ShiftPlan {
        mode,
        ddx,
        ddy,
        ddx_px,
        ddy_px,
        shift_x,
        shift_y,
        outer_clip: pinh.clip,
        outer_paint_clip: vis_clip,
        outer_group_rect: pcold.group_rect,
        group_rect_moved,
        was_clip,
        was_paint_clip,
        outer_rounded: rounded,
        was_rounded,
        inh_base,
        inh_full,
        flags: sr.flags | if clips_moved { INNER_CLIP } else { 0 },
    })
}

#[inline(always)]
fn shift_instance(q: &mut Instance, plan: &ShiftPlan) {
    // The end of a layer is all zeros, wherever the layer is.
    if q.params[1] == KIND_LAYER_END {
        return;
    }
    // Every point it places (segment ends, a wrapped image's placement, an outline glyph's
    // pen); an inner clip moves below, the outer one stays.
    q.translate_geometry(plan.shift_x, plan.shift_y);
    if (plan.flags & INNER_CLIP) != 0 {
        shift_clip(&mut q.clip, plan.was_paint_clip, plan.outer_paint_clip, plan);
    }
}

/// Moves the edges of a clip that come from inside the subtree, and puts those that come from
/// outside where they are now. What a layer holds may have open edges, which stay.
#[inline(always)]
fn shift_clip(clip: &mut [f32; 4], was: [f32; 4], now: [f32; 4], plan: &ShiftPlan) {
    for (edge, by) in [plan.shift_x, plan.shift_y, plan.shift_x, plan.shift_y].into_iter().enumerate() {
        if clip[edge] == was[edge] {
            clip[edge] = now[edge];
        } else if clip[edge] != NO_CLIP[edge] {
            clip[edge] += by;
        }
    }
}

#[inline(always)]
fn shift_offset(old: f32, delta: f32, s: f32, pow2: bool) -> f32 {
    if delta == 0.0 {
        old
    } else if !pow2 && grid(old, s) == old {
        grid(old + delta, s)
    } else {
        old + delta
    }
}

#[inline(always)]
fn shift_drawn(
    old: [f32; 4],
    h: &Inh,
    plan: &ShiftPlan,
    s: f32,
    pow2: bool,
    unsnapped: Option<(elaris_ui_motion::Rect, f32)>,
) -> [f32; 4] {
    if h.snap_off() {
        if let Some((exact, row_h)) = unsnapped {
            let mut raw = exact.edges();
            raw[0] += h.dx;
            raw[2] += h.dx;
            raw[1] += h.dy;
            raw[3] += h.dy;
            if row_h >= 0.0 {
                raw[3] = raw[1] + row_h;
            }
            let r_exact = raw.map(|v| v * s);
            let screen_r = [r_exact[0], r_exact[1], r_exact[2].max(r_exact[0]), r_exact[3].max(r_exact[1])];
            return [
                screen_r[0] / s,
                screen_r[1] / s,
                (screen_r[2] - screen_r[0]) / s,
                (screen_r[3] - screen_r[1]) / s,
            ];
        }
        let nx = if plan.ddx == 0.0 { old[0] } else { old[0] + plan.ddx };
        let ny = if plan.ddy == 0.0 { old[1] } else { old[1] + plan.ddy };
        return [nx, ny, old[2], old[3]];
    }
    let nx = if plan.ddx == 0.0 { old[0] } else if pow2 { old[0] + plan.ddx } else { grid(old[0] + plan.ddx, s) };
    let ny = if plan.ddy == 0.0 { old[1] } else if pow2 { old[1] + plan.ddy } else { grid(old[1] + plan.ddy, s) };
    [nx, ny, old[2], old[3]]
}

/// The pixel edges a fresh paint gives an element drawn at `drawn` points. At a fractional display
/// scale points don't convert back exactly, so snapped edges go through the same grid again.
#[inline(always)]
fn drawn_px([x, y, w, h]: [f32; 4], snap_off: bool, s: f32) -> [f32; 4] {
    [x, y, x + w, y + h].map(|v| if snap_off { v * s } else { grid(v, s) * s })
}

/// Moves a rounded clip handed down in the subtree. One from inside it is there only when the
/// subtree is seen: see `clear` in `plan`. That of an element out of sight may lie between whole
/// pixels, which a copy doesn't keep: nothing is drawn by it (see `same_inherited`).
#[inline(always)]
fn shift_mask(cold: &mut InhCold, plan: &ShiftPlan) {
    if cold.rounded == plan.was_rounded {
        cold.rounded = plan.outer_rounded;
    } else if let Some((mask, _)) = &mut cold.rounded {
        *mask = [mask[0] + plan.shift_x, mask[1] + plan.shift_y, mask[2] + plan.shift_x, mask[3] + plan.shift_y];
    }
}

#[inline(always)]
fn shift_hit(rect: [f32; 4], plan: &ShiftPlan) -> [f32; 4] {
    [rect[0] + plan.ddx, rect[1] + plan.ddy, rect[2] + plan.ddx, rect[3] + plan.ddy]
}

/// What node `i + d` of a copy of the subtree at `o` inherits, and where it draws: what it did
/// last paint, moved as `plan` says. `Inh::cold` still names the old entry (see `shifted_cold`),
/// and the node's parent must be in `inh_scratch`.
fn shifted_inh(rt: &RuntimeCore, plan: &ShiftPlan, i: usize, o: usize, d: usize) -> (Inh, [f32; 4]) {
    let s = rt.env.scale;
    let pow2 = is_pow2_scale(s);
    let k = &rt.paint.keep;
    let idx = i + d;
    let mut h = k.inh[o + d];
    h.dx = shift_offset(h.dx, plan.ddx, s, pow2);
    h.dy = shift_offset(h.dy, plan.ddy, s, pow2);
    h.rigid[0] = shift_offset(h.rigid[0], plan.ddx, s, pow2);
    h.rigid[1] = shift_offset(h.rigid[1], plan.ddy, s, pow2);
    let unsnapped = if h.snap_off() {
        rt.scene.exact_rect(rt.tree.nodes[idx].id).map(|rect| (rect, rt.paint.row_h[idx]))
    } else {
        None
    };
    let drawn = shift_drawn(k.drawn[o + d], &h, plan, s, pow2, unsnapped);
    if (plan.flags & INNER_CLIP) != 0 {
        if plan.mode == ShiftMode::Visible {
            let was_full = intersect(plan.was_clip, plan.was_paint_clip);
            let full = intersect(plan.outer_clip, plan.outer_paint_clip);
            shift_clip(&mut h.clip, was_full, full, plan);
            shift_clip(&mut h.paint_clip, plan.was_paint_clip, plan.outer_paint_clip, plan);
        } else {
            let n = &rt.tree.nodes[idx];
            let mut pc = if d == 0 { plan.outer_paint_clip } else { rt.paint.inh_scratch[n.parent.unwrap()].paint_clip };
            let lc = if d == 0 { plan.outer_clip } else { rt.paint.inh_scratch[n.parent.unwrap()].clip };
            if n.vis.clip.is_some() || n.vis.clip_radius.is_some() {
                pc = intersect(drawn_px(drawn, h.snap_off(), s), pc);
            }
            h.paint_clip = pc;
            h.clip = intersect(lc, pc);
        }
    }
    (h, drawn)
}

/// The cold half of `shifted_inh`: the rounded mask and the hover group's rect it hands down.
fn shifted_cold(rt: &RuntimeCore, plan: &ShiftPlan, i: usize, o: usize, d: usize) -> InhCold {
    let k = &rt.paint.keep;
    let old = k.inh[o + d].cold;
    let mut cold = old.checked_sub(1).map_or(InhCold::DEFAULT, |c| k.inh_cold[c as usize]);
    let groups = (plan.flags & INNER_HOVER) != 0 || plan.group_rect_moved;
    if old == 0 && !groups {
        return cold;
    }
    shift_mask(&mut cold, plan);
    if groups {
        let n = &rt.tree.nodes[i + d];
        if n.vis.tracks_hover_paint() || n.vis_flags.hover_group() {
            cold.group_rect = shift_hit(cold.group_rect, plan);
        } else if d == 0 {
            cold.group_rect = plan.outer_group_rect;
        } else {
            let p_cold = rt.paint.inh_scratch[n.parent.unwrap()].cold;
            cold.group_rect = if p_cold == 0 { inh::DEFAULT_GROUP_RECT } else { rt.paint.inh_cold[p_cold as usize - 1].group_rect };
        }
    }
    cold
}

/// Executes a scroll-translated subtree copy from `o..o+len` into `i..end`.
pub(super) fn copy_shifted(rt: &mut RuntimeCore, i: usize, o: usize, end: usize, plan: ShiftPlan, glyph_count: &mut usize) {
    let s = rt.env.scale;
    let pow2 = is_pow2_scale(s);
    let len = end - i;
    let k = &mut rt.paint.keep;
    k.open.pop();
    let r = k.prev[o];
    let range = |a: [u32; 2]| a[0] as usize..a[1] as usize;
    let at = [rt.instances.len(), rt.hit.hits.len(), rt.hit.overlay_hits.len(), k.pages.len(), k.images.len()];
    let at_wheel = rt.hit.wheel_hits.len();
    let (at_help, at_drop) = (rt.hit.help_hits.len(), rt.hit.drop_hits.len());

    if plan.mode == ShiftMode::Visible {
        rt.instances.extend_from_slice(&k.instances[range(r.inst)]);
        for q in &mut rt.instances[at[0]..] {
            shift_instance(q, &plan);
        }
        let mut copied_mark = false;
        if rt.track_marks {
            rt.marks.resize(at[0], 0);
            let copied = &k.marks[range(r.inst)];
            if k.has_marks && !rt.paint.has_compositor_markers && copied.iter().any(|&m| m != 0) {
                copied_mark = true;
            }
            rt.marks.extend_from_slice(copied);
        }
        if copied_mark {
            rt.paint.has_compositor_markers = true;
        }
        rt.hit.hits.extend(k.hits[range(r.hits)].iter().map(|&(id, rect)| (id, shift_hit(rect, &plan))));
        rt.hit.wheel_hits.extend(k.wheel[range(r.wheel)].iter().map(|&(id, rect)| (id, shift_hit(rect, &plan))));
        let seq = |sq: usize| sq + at[1] - r.hits[0] as usize;
        rt.hit.help_hits.extend(k.help[range(r.help)].iter().map(|&(id, rect, sq, l)| (id, shift_hit(rect, &plan), seq(sq), l)));
        rt.hit.drop_hits.extend(k.drop[range(r.drop)].iter().map(|&(id, rect, sq)| (id, shift_hit(rect, &plan), seq(sq))));
        let pages = range(r.pages);
        k.pages.extend_from_slice(&k.prev_pages[pages.clone()]);
        for &(page, texels) in &k.prev_pages[pages] {
            rt.text.touch_quad(page, texels);
        }
        k.images.extend_from_slice(&k.prev_images[range(r.images)]);
        *glyph_count += (r.glyphs[1] - r.glyphs[0]) as usize;
    }

    rt.paint.drawn_scale[i..end].copy_from_slice(&k.drawn_scale[o..o + len]);
    rt.paint.seen[i..end].copy_from_slice(&k.seen[o..o + len]);

    let has_hover = (plan.flags & INNER_HOVER) != 0;
    let has_sticky = rt.tree.has_sticky;
    let (mut last_old_cold, mut last_new_cold) = (0u32, 0u32);
    for d in 0..len {
        let idx = i + d;
        let old_idx = o + d;
        let (mut h, new_drawn) = shifted_inh(rt, &plan, i, o, d);
        rt.paint.drawn[idx] = new_drawn;
        let old_cold = h.cold;
        if has_hover || plan.group_rect_moved {
            let cold = shifted_cold(rt, &plan, i, o, d);
            let parent_cold = if d == 0 { 0 } else { rt.paint.inh_scratch[rt.tree.nodes[idx].parent.unwrap()].cold };
            h.cold = if cold == InhCold::DEFAULT {
                0
            } else if parent_cold != 0 && rt.paint.inh_cold[parent_cold as usize - 1] == cold {
                parent_cold
            } else {
                let next_idx = rt.paint.inh_cold.len() as u32 + 1;
                rt.paint.inh_cold.push(cold);
                next_idx
            };
        } else if old_cold != 0 {
            h.cold = if old_cold == last_old_cold {
                last_new_cold
            } else if let Some(p) = rt.tree.nodes[idx].parent
                && p >= i
                && rt.paint.keep.inh[o + (p - i)].cold == old_cold
            {
                rt.paint.inh_scratch[p].cold
            } else {
                let val = shifted_cold(rt, &plan, i, o, d);
                let next_idx = rt.paint.inh_cold.len() as u32 + 1;
                rt.paint.inh_cold.push(val);
                last_old_cold = old_cold;
                last_new_cold = next_idx;
                next_idx
            };
        }
        rt.paint.inh_scratch[idx] = h;

        if has_sticky {
            let sf = rt.paint.keep.sticky_frame[old_idx];
            rt.scroll.sticky_frame[idx] = [sf[0], sf[1], sf[2] + plan.ddy, sf[3] + plan.ddy, sf[4], sf[5], sf[6] + plan.ddx, sf[7] + plan.ddx];
        }
    }

    let has_clip = (plan.flags & INNER_CLIP) != 0;
    let k = &mut rt.paint.keep;
    let shift_range = |a: [u32; 2], from: u32, to: usize| a.map(|v| v - from + to as u32);
    let glyphs = *glyph_count as u32 - (r.glyphs[1] - r.glyphs[0]);
    for d in 0..len {
        let idx = i + d;
        let p = k.prev[o + d];
        let mut ps = k.prev_shift[o + d];
        ps.origin = [
            shift_offset(ps.origin[0], plan.ddx, s, pow2),
            shift_offset(ps.origin[1], plan.ddy, s, pow2),
            shift_offset(ps.origin[2], plan.ddx, s, pow2),
            shift_offset(ps.origin[3], plan.ddy, s, pow2),
        ];
        ps.bounds = [ps.bounds[0] + plan.ddx_px, ps.bounds[1] + plan.ddy_px, ps.bounds[2] + plan.ddx_px, ps.bounds[3] + plan.ddy_px];
        ps.cull = [ps.cull[0] + plan.ddx_px, ps.cull[1] + plan.ddy_px, ps.cull[2] + plan.ddx_px, ps.cull[3] + plan.ddy_px];
        let new_inh = if d == 0 {
            ps.inh_base = plan.inh_base;
            plan.inh_full
        } else if !has_clip && !has_hover && !plan.group_rect_moved {
            inh_key_from_base(ps.inh_base, ps.origin, plan.outer_group_rect)
        } else {
            let parent_idx = rt.tree.nodes[idx].parent.unwrap();
            let mut cpinh = rt.paint.inh_scratch[parent_idx];
            let mut cp_cold = if cpinh.cold == 0 { InhCold::DEFAULT } else { rt.paint.inh_cold[cpinh.cold as usize - 1] };
            cp_cold.first_fade = 1.0;
            let is_default_cold = cp_cold == InhCold::DEFAULT;
            let row_dy = rt.paint.row_dy[idx];
            cpinh.dy += row_dy;
            cpinh.grow_rigid(row_dy);
            let (full, base) = inh_keys_for(&rt.tree.nodes, has_sticky, &rt.scroll.sticky_frame, idx, &cpinh, &cp_cold, is_default_cold);
            ps.inh_base = base;
            full
        };
        k.shift[idx] = ps;
        k.recs[idx] = PaintRec {
            inh: new_inh,
            end: k.end[idx],
            inst: shift_range(p.inst, r.inst[0], at[0]),
            hits: shift_range(p.hits, r.hits[0], at[1]),
            wheel: shift_range(p.wheel, r.wheel[0], at_wheel),
            overlay: shift_range(p.overlay, r.overlay[0], at[2]),
            help: shift_range(p.help, r.help[0], at_help),
            drop: shift_range(p.drop, r.drop[0], at_drop),
            pages: shift_range(p.pages, r.pages[0], at[3]),
            images: shift_range(p.images, r.images[0], at[4]),
            glyphs: shift_range(p.glyphs, r.glyphs[0], glyphs as usize),
            ..p
        };
    }
    // `copy_shifted` popped `i` from `k.open` and skipped `keep_close`, so fold its shifted
    // metadata into its freshly painted parent.
    if let Some(p) = rt.tree.nodes[i].parent {
        let closed = k.recs[i];
        k.recs[p].keep &= closed.keep;
        fold_into_parent(&rt.tree.nodes, &mut k.shift, closed, i, p);
    }
    k.kept += len;
    if plan.mode == ShiftMode::Visible {
        k.shifted += len;
    }
}

/// Fractional-scale rounding tolerance for `check_shifted`: preserves the `1e-4` pt floor near
/// the origin and scales by 4 `f32` ULPs of the dominant coordinate magnitude so ordinary rounding
/// on large coordinates does not false-trip while real subpixel shifts remain rejected.
#[inline(always)]
fn near_coord(a: f32, b: f32, ref_mag: f32) -> bool {
    if !a.is_finite() || !b.is_finite() { return false; }
    let mag = a.abs().max(b.abs()).max(if ref_mag.is_finite() { ref_mag.abs() } else { 0.0 });
    let ulp = if mag < f32::MAX { mag.next_up() - mag } else { mag - mag.next_down() };
    (a - b).abs() <= 1e-4_f32.max(4.0 * ulp)
}

#[inline(always)]
fn near_rect(a: [f32; 4], b: [f32; 4], ref_r: [f32; 4], pow2: bool) -> bool {
    if pow2 { (0..4).all(|e| a[e].is_finite() && a[e] == b[e]) } else { (0..4).all(|e| near_coord(a[e], b[e], ref_r[e])) }
}

/// Whether a node hands down the same from a copy as from a paint. Exact at whole display scales.
/// At fractional ones points round a little differently each time they move, so offsets and rects
/// may be a few ULPs apart. An empty clip cuts everything, wherever its edges are. A node out of
/// sight draws nothing by its paint clip, rounded mask or snap parent, and a paint may reset them
/// or leave them between whole pixels.
fn same_inherited(painted: (&Inh, &InhCold), copied: (&Inh, &InhCold), seen: bool, pow2: bool) -> bool {
    let shown = |(h, c): (&Inh, &InhCold)| {
        let area = |c: [f32; 4]| if c[2] <= c[0] || c[3] <= c[1] { [0.0; 4] } else { c };
        let (mut h, mut c) = (*h, *c);
        (h.clip, h.paint_clip) = (area(h.clip), area(h.paint_clip));
        if !seen {
            (h.paint_clip, c.rounded, c.snap_parent) = ([0.0; 4], None, None);
        }
        (h, c)
    };
    let (ours, theirs) = (shown(painted), shown(copied));
    let (painted, copied) = ((&ours.0, &ours.1), (&theirs.0, &theirs.1));
    if pow2 {
        let key = |(h, c): (&Inh, &InhCold)| super::inh_keys(h, c, *c == InhCold::DEFAULT).0;
        return key(painted) == key(copied);
    }
    let near = |a: f32, b: f32| a == b || near_coord(a, b, b);
    let near2 = |a: [f32; 2], b: [f32; 2]| near(a[0], b[0]) && near(a[1], b[1]);
    let near4 = |a: [f32; 4], b: [f32; 4]| (0..4).all(|e| near(a[e], b[e]));
    // Every field by name, so a new one can't be left out.
    let Inh { opacity, paint_opacity, hit_opacity, scale, dx, dy, clip, paint_clip, group, mark, turn, cold: _, rigid, scale_motion, flags, popup, covers_native } = *painted.0;
    let b = copied.0;
    let InhCold {
        first_fade, fade, fade_origin, paint_fade, paint_fade_origin, rounded, outer, anchor, anchor_to, blur,
        brightness, cover, pressed, press_to, group_rect, group_hidden, still, held, scale_target, press_off_by,
        snap_steady, snap_contain, snap_offset, snap_phase, snap_layer, snap_parent,
    } = *painted.1;
    let c = copied.1;
    let mask = match (rounded, c.rounded) {
        (Some((a, ar)), Some((b, br))) => near4(a, b) && near4(ar, br),
        (a, b) => a.is_none() && b.is_none(),
    };
    (opacity, paint_opacity, hit_opacity, scale, group) == (b.opacity, b.paint_opacity, b.hit_opacity, b.scale, b.group)
        && (mark, turn, flags, popup, covers_native) == (b.mark, b.turn, b.flags, b.popup, b.covers_native)
        && scale_motion == b.scale_motion
        && near(dx, b.dx) && near(dy, b.dy) && near2(rigid, b.rigid)
        && near4(clip, b.clip) && near4(paint_clip, b.paint_clip)
        && (first_fade, blur, brightness, pressed, scale_target) == (c.first_fade, c.blur, c.brightness, c.pressed, c.scale_target)
        && (fade, paint_fade, outer) == (c.fade, c.paint_fade, c.outer)
        && near4(fade_origin, c.fade_origin) && near4(paint_fade_origin, c.paint_fade_origin)
        && mask && near4(group_rect, c.group_rect)
        && (group_hidden, press_to, still, held) == (c.group_hidden, c.press_to, c.still, c.held)
        && (anchor, anchor_to, cover, press_off_by) == (c.anchor, c.anchor_to, c.cover, c.press_off_by)
        && (snap_steady, snap_contain, snap_offset, snap_phase) == (c.snap_steady, c.snap_contain, c.snap_offset, c.snap_phase)
        && (snap_layer, snap_parent) == (c.snap_layer, c.snap_parent)
}

/// Debug builds: verifies that freshly painting subtree `r` matched what `copy_shifted` would
/// have produced from `o`.
pub(super) fn check_shifted(rt: &mut RuntimeCore, r: usize, o: usize, plan: ShiftPlan) {
    let s = rt.env.scale;
    let pow2 = is_pow2_scale(s);
    let k = &rt.paint.keep;
    let (now, was) = (k.recs[r], k.prev[o]);
    let range = |a: [u32; 2]| a[0] as usize..a[1] as usize;
    let bytes = bytemuck::cast_slice::<Instance, u8>;
    let mut differ = Vec::new();

    if plan.mode == ShiftMode::Offscreen {
        if now.inst[0] != now.inst[1] { differ.push("instances"); }
        if now.hits[0] != now.hits[1] { differ.push("hits"); }
        if now.wheel[0] != now.wheel[1] { differ.push("wheel hits"); }
        if now.help[0] != now.help[1] { differ.push("help hits"); }
        if now.drop[0] != now.drop[1] { differ.push("drop hits"); }
    } else {
        // Each instance against its shifted twin, one at a time: a list of them would be a heap
        // allocation in every scroll frame of a debug build (`tests/alloc.rs`).
        let (painted, kept) = (&rt.instances[range(now.inst)], &k.instances[range(was.inst)]);
        let same = painted.len() == kept.len() && painted.iter().zip(kept).all(|(p, q)| {
            let mut expected = *q;
            shift_instance(&mut expected, &plan);
            // Where a wrapped picture's tile starts is its box's corner plus a part of the tile:
            // moving that sum rounds unlike adding the part to the moved corner.
            if p.params[1] == KIND_IMAGE && (0..2).all(|e| near_coord(p.border[e], expected.border[e], q.border[e])) {
                (expected.border[0], expected.border[1]) = (p.border[0], p.border[1]);
            }
            bytes(std::slice::from_ref(p)) == bytes(std::slice::from_ref(&expected))
        });
        if !same { differ.push("instances"); }
        let (ah, bh) = (&rt.hit.hits[range(now.hits)], &k.hits[range(was.hits)]);
        if ah.len() != bh.len() || ah.iter().zip(bh).any(|(&(id1, r1), &(id2, r2))| id1 != id2 || !near_rect(r1, shift_hit(r2, &plan), r2, pow2)) {
            differ.push("hits");
        }
        let (aw, bw) = (&rt.hit.wheel_hits[range(now.wheel)], &k.wheel[range(was.wheel)]);
        if aw.len() != bw.len() || aw.iter().zip(bw).any(|(&(id1, r1), &(id2, r2))| id1 != id2 || !near_rect(r1, shift_hit(r2, &plan), r2, pow2)) {
            differ.push("wheel hits");
        }
        let (ahe, bhe) = (&rt.hit.help_hits[range(now.help)], &k.help[range(was.help)]);
        if ahe.len() != bhe.len() || ahe.iter().zip(bhe).any(|(&(id1, r1, s1, l1), &(id2, r2, s2, l2))| {
            id1 != id2 || !near_rect(r1, shift_hit(r2, &plan), r2, pow2) || s1 - now.hits[0] as usize != s2 - was.hits[0] as usize || l1 != l2
        }) {
            differ.push("help hits");
        }
        let (ad, bd) = (&rt.hit.drop_hits[range(now.drop)], &k.drop[range(was.drop)]);
        if ad.len() != bd.len() || ad.iter().zip(bd).any(|(&(id1, r1, s1), &(id2, r2, s2))| {
            id1 != id2 || !near_rect(r1, shift_hit(r2, &plan), r2, pow2) || s1 - now.hits[0] as usize != s2 - was.hits[0] as usize
        }) {
            differ.push("drop hits");
        }
    }
    if rt.track_marks && rt.marks.get(range(now.inst)) != k.marks.get(range(was.inst)) { differ.push("marks"); }
    let len = k.end[r] as usize - r;
    let drawn_differ = (0..len).any(|d| {
        let idx = r + d;
        let a = rt.paint.drawn[idx];
        let was = k.inh[o + d];
        let snap_off = was.snap_off();
        let on_grid = pow2 || (grid(was.dx, s) == was.dx && grid(was.dy, s) == was.dy);
        let old = k.drawn[o + d];
        let b = shifted_inh(rt, &plan, r, o, d).1;
        let rx = (a[0] + a[2]).abs().max((b[0] + b[2]).abs()).max(old[0].abs() + old[2].abs());
        let ry = (a[1] + a[3]).abs().max((b[1] + b[3]).abs()).max(old[1].abs() + old[3].abs());
        if snap_off {
            if on_grid { a != b } else { !near_rect(a, b, [old[0], old[1], rx, ry], false) }
        } else if pow2 {
            a != b
        } else {
            a[0] != b[0] || a[1] != b[1] || !near_coord(a[2], b[2], rx) || !near_coord(a[3], b[3], ry)
        }
    });
    if drawn_differ || rt.paint.drawn_scale[r..r + len] != k.drawn_scale[o..o + len] || rt.paint.seen[r..r + len] != k.seen[o..o + len] {
        differ.push("drawn rects");
    }
    let inherited_differ = (0..len).any(|d| {
        let (copied, _) = shifted_inh(rt, &plan, r, o, d);
        let painted = &rt.paint.inh_scratch[r + d];
        let cold = painted.cold.checked_sub(1).map_or(InhCold::DEFAULT, |c| rt.paint.inh_cold[c as usize]);
        !same_inherited((painted, &cold), (&copied, &shifted_cold(rt, &plan, r, o, d)), rt.paint.seen[r + d], pow2)
    });
    if inherited_differ { differ.push("inherited state"); }
    if rt.tree.has_sticky {
        let sticky_differ = (0..len).any(|d| {
            let a = rt.scroll.sticky_frame[r + d];
            let sf = k.sticky_frame[o + d];
            let b = [sf[0], sf[1], sf[2] + plan.ddy, sf[3] + plan.ddy, sf[4], sf[5], sf[6] + plan.ddx, sf[7] + plan.ddx];
            if pow2 { a != b } else { (0..8).any(|e| a[e] != b[e] && !near_coord(a[e], b[e], sf[e])) }
        });
        if sticky_differ { differ.push("sticky frames"); }
    }
    if rt.hit.overlay_hits[range(now.overlay)] != k.overlay[range(was.overlay)] { differ.push("overlay hits"); }
    if now.glyphs[1] - now.glyphs[0] != was.glyphs[1] - was.glyphs[0] { differ.push("glyph count"); }
    if k.pages[range(now.pages)] != k.prev_pages[range(was.pages)] { differ.push("atlas pages"); }
    if k.images[range(now.images)] != k.prev_images[range(was.images)] { differ.push("held images"); }
    if !differ.is_empty() && !(plan.mode == ShiftMode::Visible && rt.held_images_raced(was.images, &differ)) {
        let path = rt.tree.nodes[r].path.as_str();
        rt.paint.keep.record_mismatch(true, path, &differ);
    }
}

#[cfg(test)]
#[path = "shift_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "shift_reach_tests.rs"]
mod reach_tests;
#[cfg(test)]
#[path = "shift_card_tests.rs"]
mod card_tests;
#[cfg(test)]
#[path = "shift_shadow_tests.rs"]
mod shadow_tests;
#[cfg(test)]
#[path = "shift_unsnapped_tests.rs"]
mod unsnapped_tests;
#[cfg(test)]
#[path = "shift_hidden_hover_tests.rs"]
mod hidden_hover_tests;
#[cfg(test)]
#[path = "shift_layer_tests.rs"]
mod layer_tests;
