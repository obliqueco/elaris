// SPDX-License-Identifier: GPL-3.0-only

//! The QR code a phone scans to answer a passkey ceremony.

use elaris::engine_api::QrCode;
use elaris_ui::{El, Shape, canvas_with};

use crate::ui::theme;

/// The code drawn dark on light with its quiet border, whatever the theme: a camera reads it by
/// contrast.
pub(super) fn view(code: &QrCode) -> El {
    let code = code.clone();
    canvas_with(move |[width, height], _| {
        let side = width.min(height);
        let quiet = theme::PASSKEY_QR_QUIET_MODULES;
        let module = side / (code.size as f32 + 2.0 * quiet);
        let mut shape = Shape::new().rect([0.0, 0.0, side, side], theme::PASSKEY_QR_LIGHT);
        for row in 0..code.size {
            for column in 0..code.size {
                if code.is_dark(column, row) {
                    shape = shape.rect(
                        [
                            (column as f32 + quiet) * module,
                            (row as f32 + quiet) * module,
                            module,
                            module,
                        ],
                        theme::PASSKEY_QR_DARK,
                    );
                }
            }
        }
        shape
    })
    .size(theme::PASSKEY_QR_SIDE, theme::PASSKEY_QR_SIDE)
    .radius(elaris_ui::tok::radius::MD)
    .clip_rounded(elaris_ui::tok::radius::MD)
    .label("QR code to scan with your phone")
}
