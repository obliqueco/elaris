//! `ImageCache::url`: an image by URL. A URL without a scheme is a path and a `file:` URL names one;
//! both load like `ImageCache::file`.
use super::{Image, ImageCache, ImageError, Input, icon_pixels};

impl ImageCache {
    /// The image at `url`, shared by URL, size and scale like [`ImageCache::file`] (SVG
    /// rasterizes to fit `size_pt` at `scale`; other formats ignore both). Pending until it
    /// arrives, then the cache's waker redraws.
    ///
    /// On web the browser fetches `url`, relative to the page, and decodes it off the main
    /// thread, following the raster formats Chrome decodes in every browser: PNG (APNG animates),
    /// JPEG, GIF (animates), WebP (animates), BMP, ICO, AVIF (stills and sequence first frame)
    /// and JPEG XL, turned upright by EXIF orientation. Animated GIF, WebP and APNG decode every
    /// frame through WebCodecs `ImageDecoder` where available (Chrome, Edge and Firefox) and fall
    /// back to their first frame through `createImageBitmap` where `ImageDecoder` is absent.
    /// `image/svg+xml` and `.svg`/`.svgz` URLs rasterize with Rune's SVG renderer. Images over
    /// 8192 pixels a side, failed requests and cross-origin images without CORS resolve to
    /// [`Image::error`]. On native, where Rune has no HTTP client, a path or `file:` URL loads
    /// like [`ImageCache::file`] and other URLs fail; fetch those bytes yourself and call
    /// [`ImageCache::load`].
    pub fn url(&self, url: &str, size_pt: f32, scale: f32) -> Image {
        let px = icon_pixels(size_pt, scale);
        let mut hash = blake3::Hasher::new();
        hash.update(b"rune-url\0");
        hash.update(url.as_bytes());
        hash.update(&[0]);
        hash.update(&px.to_le_bytes());
        self.request(*hash.finalize().as_bytes(), Input::Url(url.to_owned(), px))
    }

    /// One image in several sizes, as an HTML `srcset`: `sources` are `(url, width in pixels)`,
    /// and this loads the narrowest at least `size_pt × scale` pixels wide (or the widest), as
    /// [`ImageCache::url`]. Pass the width the image shows at, so a phone fetches the small
    /// file; images are shared by the file chosen, so a window resizing within one file's range
    /// loads nothing new. An `--html` export writes every source, so the browser picks one
    /// too. SVG sources rasterize at their listed width.
    pub fn url_set(&self, sources: &[(&str, u32)], size_pt: f32, scale: f32) -> Image {
        let need = (size_pt * scale).ceil();
        let mut sorted = sources.to_vec();
        sorted.sort_by_key(|s| s.1);
        let Some(&(url, width)) = sorted.iter().find(|s| s.1 as f32 >= need).or(sorted.last()) else {
            return self.url("", size_pt, scale);
        };
        let srcset: String = sorted.iter().map(|(u, w)| format!("{u} {w}w")).collect::<Vec<_>>().join(", ");
        let mut hash = blake3::Hasher::new();
        hash.update(b"rune-url-set\0");
        hash.update(url.as_bytes());
        hash.update(&[0]);
        hash.update(srcset.as_bytes());
        self.request_set(*hash.finalize().as_bytes(), Input::Url(url.to_owned(), width.max(1)), Some(srcset.into()))
    }
}

/// The file a native `url` names: a path with no scheme, or a `file:` URL.
pub(super) fn file_path(url: &str) -> Result<std::path::PathBuf, ImageError> {
    let scheme = url
        .split_once(':')
        .map(|(s, _)| s)
        // A one-letter "scheme" is a Windows drive.
        .filter(|s| {
            s.len() > 1
                && s.starts_with(|c: char| c.is_ascii_alphabetic())
                && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        });
    let Some(scheme) = scheme else { return Ok(url.into()) };
    let unsupported =
        || ImageError(format!("{url}: only web fetches URLs; on native fetch the bytes and call ImageCache::load"));
    if !scheme.eq_ignore_ascii_case("file") {
        return Err(unsupported());
    }
    let rest = &url[scheme.len() + 1..];
    let path = match rest.strip_prefix("//") {
        Some(rest) => rest.strip_prefix("localhost").unwrap_or(rest),
        None => rest,
    };
    if !path.starts_with('/') {
        return Err(unsupported());
    }
    let path = percent_decode(path).ok_or_else(|| ImageError(format!("{url}: not a valid file URL")))?;
    // `file:///C:/x` names `C:/x` on Windows.
    #[cfg(windows)]
    let path = match path.as_bytes() {
        [b'/', d, b':', ..] if d.is_ascii_alphabetic() => path[1..].to_owned(),
        _ => path,
    };
    Ok(path.into())
}

/// The bytes of the font file a native `url` names (`App::font_url`).
#[doc(hidden)]
pub fn font_file(url: &str) -> Result<Vec<u8>, ImageError> {
    let path = file_path(url)?;
    super::read_regular_file(&path)
}

fn percent_decode(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        if b != b'%' {
            out.push(b);
            continue;
        }
        let digit = |b: Option<u8>| (b? as char).to_digit(16);
        out.push((digit(bytes.next())? * 16 + digit(bytes.next())?) as u8);
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
#[path = "from_url_tests.rs"]
mod tests;
