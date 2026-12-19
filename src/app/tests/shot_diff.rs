// SPDX-License-Identifier: GPL-3.0-only

//! Compares a screenshot with its baseline by pixel, so a different GPU's rounding is not a regression.
//!
//! `ELARIS_SHOTS_TOLERANCE` is the per-channel difference (0-255) ignored; it defaults to [`DEFAULT_TOLERANCE`].
//! A mismatch also writes `<name>.diff.png` beside the capture: changed pixels in red over a faded copy of it.

use elaris_ui::render::write_png;
use std::path::Path;

/// Enough to absorb anti-aliasing differences between GPUs and drivers, far below a visible change.
pub(super) const DEFAULT_TOLERANCE: u8 = 2;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Difference {
    pub changed: usize,
    pub total: usize,
    pub largest: u8,
}

pub(super) fn tolerance() -> u8 {
    std::env::var("ELARIS_SHOTS_TOLERANCE")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_TOLERANCE)
}

struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn read(path: &Path) -> Result<Image, String> {
    let file = std::fs::File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let mut pixels = vec![0; reader.output_buffer_size().ok_or("image too large")?];
    let info = reader
        .next_frame(&mut pixels)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    pixels.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => pixels,
        png::ColorType::Rgb => pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        other => return Err(format!("{}: unsupported {other:?} PNG", path.display())),
    };
    Ok(Image {
        width: info.width,
        height: info.height,
        rgba,
    })
}

/// How the capture at `output` differs from `reference`, or `None` when it matches within `tolerance`.
/// Writes the diff image when it does not.
pub(super) fn compare(
    reference: &Path,
    output: &Path,
    tolerance: u8,
) -> Result<Option<Difference>, String> {
    let (expected, actual) = (read(reference)?, read(output)?);
    if (expected.width, expected.height) != (actual.width, actual.height) {
        return Err(format!(
            "{}: baseline is {}x{}, capture is {}x{}",
            output.display(),
            expected.width,
            expected.height,
            actual.width,
            actual.height
        ));
    }
    let mut diff = Vec::with_capacity(actual.rgba.len());
    let (mut changed, mut largest) = (0, 0);
    let (actual_pixels, expected_pixels) = (
        actual.rgba.as_chunks::<4>().0,
        expected.rgba.as_chunks::<4>().0,
    );
    for (a, b) in actual_pixels.iter().zip(expected_pixels) {
        let delta = a
            .iter()
            .zip(b)
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0);
        if delta > tolerance {
            changed += 1;
            largest = largest.max(delta);
            diff.extend([255, 0, 0, 255]);
        } else {
            // A faded copy keeps the change in context.
            diff.extend([a[0] / 2 + 127, a[1] / 2 + 127, a[2] / 2 + 127, 255]);
        }
    }
    if changed == 0 {
        return Ok(None);
    }
    let name = output.file_stem().unwrap_or_default().to_string_lossy();
    write_png(
        &output.with_file_name(format!("{name}.diff.png")),
        actual.width,
        actual.height,
        &diff,
    )
    .map_err(|error| error.to_string())?;
    Ok(Some(Difference {
        changed,
        total: (actual.width * actual.height) as usize,
        largest,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(dir: &Path, name: &str, pixel: [u8; 4]) -> std::path::PathBuf {
        let path = dir.join(name);
        let rgba: Vec<u8> = pixel.iter().copied().cycle().take(4 * 4 * 4).collect();
        write_png(&path, 4, 4, &rgba).unwrap();
        path
    }

    #[test]
    fn small_differences_pass_and_large_ones_report_a_diff_image() {
        let dir = tempfile::tempdir().unwrap();
        let base = capture(dir.path(), "base.png", [10, 20, 30, 255]);
        let near = capture(dir.path(), "near.png", [11, 21, 29, 255]);
        let far = capture(dir.path(), "far.png", [90, 20, 30, 255]);
        assert_eq!(compare(&base, &near, 2), Ok(None));
        assert_eq!(
            compare(&base, &far, 2),
            Ok(Some(Difference {
                changed: 16,
                total: 16,
                largest: 80
            }))
        );
        assert!(dir.path().join("far.diff.png").is_file());
        assert!(!dir.path().join("near.diff.png").exists());
    }

    #[test]
    fn a_different_size_is_an_error_not_a_pass() {
        let dir = tempfile::tempdir().unwrap();
        let base = capture(dir.path(), "base.png", [0, 0, 0, 255]);
        let wide = dir.path().join("wide.png");
        write_png(&wide, 8, 2, &[0; 8 * 2 * 4]).unwrap();
        assert!(compare(&base, &wide, 2).is_err());
    }
}
