// SPDX-License-Identifier: GPL-3.0-only

//! Reusable surface treatments. Callers keep their layout, native material and input handling.

use elaris_ui::{Anim, Color, Curve, Easing, El};

use crate::ui::theme::{self, Theme};

pub(in crate::ui) fn current_tab(tab: El, theme: &Theme) -> El {
    tab.fill(theme.tab_active)
}

/// Splits in the rail, the favourites grid and the horizontal strip share one silhouette.
pub(in crate::ui) fn split_tab(group: El, shown: bool, theme: &Theme) -> El {
    if shown {
        current_tab(group, theme)
    } else {
        group.fill(theme.address_field)
    }
}

/// A single elevation for anchored utility panels. The caller can still opt into native glass.
pub(in crate::ui) fn popover(frame: El, radius: f32, fill: Color, theme: &Theme) -> El {
    frame
        .radius(radius)
        .continuous_corners()
        .fill(fill)
        .border(1.0, theme.overlay_border)
        .shadow(
            theme::MENU_SHADOW_Y,
            theme::MENU_SHADOW_BLUR,
            theme.overlay_shadow,
        )
}

pub(in crate::ui) fn quick_reveal(panel: El, reduced: bool) -> El {
    let enter = if reduced {
        Anim::INSTANT
    } else {
        Anim::new(Curve::tween(0.12, Easing::EASE_OUT))
    };
    panel
        .instant_changes()
        .transition(theme::overlay_reveal(reduced))
        .transition_motion(enter, Anim::INSTANT)
}
