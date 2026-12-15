//! Where the preview's images come from.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
};

use gpui_kit::*;

/// Decoded `data:` images kept between frames. A document rarely embeds
/// more than a handful; past this the cache starts over.
const DATA_IMAGE_CACHE_LIMIT: usize = 64;

/// Where the pictures a piece of Markdown names come from. Everything drawn
/// from that Markdown goes through the same one, footnotes included.
pub type Images = Arc<dyn Fn(&SharedUri) -> ImageSource + Send + Sync>;

/// The pictures of a document in `base_dir`, as [`resolve_image`] finds
/// them.
pub fn document_images(base_dir: Option<&Path>, remote_images: bool) -> Images {
    let base_dir = base_dir.map(Path::to_path_buf);
    Arc::new(move |uri| resolve_image(uri, base_dir.as_deref(), remote_images))
}

/// Only pictures written out in the Markdown itself; see [`embedded_image`].
pub fn embedded_images() -> Images {
    Arc::new(embedded_image)
}

/// Resolves an image reference from a document in `base_dir`.
///
/// `data:` URLs are decoded here, `http(s)` URLs are fetched when
/// `remote_images` allows it, and anything else is a file path, relative to
/// the document unless absolute.
pub(super) fn resolve_image(
    uri: &SharedUri,
    base_dir: Option<&Path>,
    remote_images: bool,
) -> ImageSource {
    let raw: &str = uri.as_ref();
    if raw.starts_with("data:") {
        return match data_image(raw) {
            Some(image) => ImageSource::from(image),
            None => missing_image(),
        };
    }
    if raw.starts_with("http://") || raw.starts_with("https://") {
        if remote_images {
            return ImageSource::from(uri.clone());
        }
        return missing_image();
    }

    ImageSource::from(file_named(raw, base_dir))
}

/// The file an address that is not on the network names, for a document in
/// `base_dir`: a `file://` address or a path, from the document's folder
/// unless it is whole, and from the user's own folder where it begins with
/// `~/`, as a path typed by hand often does.
fn file_named(address: &str, base_dir: Option<&Path>) -> PathBuf {
    let address = match address.strip_prefix("file://") {
        // A file address may name this machine before the path.
        Some(rest) => rest.strip_prefix("localhost").unwrap_or(rest),
        None => address,
    };
    let decoded = percent_decode(address);
    let from_home = decoded
        .strip_prefix("~/")
        .or_else(|| decoded.strip_prefix("~\\"))
        .and_then(|rest| Some(std::env::home_dir()?.join(rest)));
    let path = from_home.unwrap_or_else(|| PathBuf::from(&decoded));
    match base_dir {
        Some(base_dir) if path.is_relative() => base_dir.join(path),
        _ => path,
    }
}

/// A picture only where it is written out in the address itself. Anything
/// that would have to be fetched, from the network or from a file, is left
/// out: for text that did not come from the user, which may name any
/// address it likes.
fn embedded_image(uri: &SharedUri) -> ImageSource {
    let raw: &str = uri.as_ref();
    match raw.starts_with("data:").then(|| data_image(raw)).flatten() {
        Some(image) => ImageSource::from(image),
        None => missing_image(),
    }
}

/// A source that never loads, so the image shows its fallback without a
/// request being made.
fn missing_image() -> ImageSource {
    ImageSource::from(PathBuf::new())
}

/// Decodes a `data:` URL into an image, remembering the result: the
/// resolver runs every frame, and decoding a large image each time would
/// show.
fn data_image(url: &str) -> Option<Arc<Image>> {
    static CACHE: LazyLock<Mutex<HashMap<String, Option<Arc<Image>>>>> =
        LazyLock::new(Default::default);

    let mut cache = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(image) = cache.get(url) {
        return image.clone();
    }
    if cache.len() >= DATA_IMAGE_CACHE_LIMIT {
        cache.clear();
    }
    let image = decode_data_image(url);
    cache.insert(url.to_string(), image.clone());
    image
}

fn decode_data_image(url: &str) -> Option<Arc<Image>> {
    let data = data_url::DataUrl::process(url).ok()?;
    let mime = data.mime_type();
    if mime.type_ != "image" {
        return None;
    }
    let format = match mime.subtype.as_str() {
        "png" => ImageFormat::Png,
        "jpeg" | "jpg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "svg+xml" => ImageFormat::Svg,
        "bmp" => ImageFormat::Bmp,
        "tiff" => ImageFormat::Tiff,
        _ => return None,
    };
    let (bytes, _) = data.decode_to_vec().ok()?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

/// The file `address` names, as a link or a picture of a document in
/// `base_dir` writes it: `None` where it is somewhere on the network or a
/// place in the document itself. Whether the file is there is not looked at.
pub fn local_path(address: &str, base_dir: Option<&Path>) -> Option<PathBuf> {
    let address = address.trim();
    if address.is_empty() || crate::markdown::is_web_address(address) {
        return None;
    }
    Some(file_named(address, base_dir))
}

/// Decodes `%20`-style escapes, which Markdown image paths and file URLs
/// use for spaces and non-ASCII names.
pub(crate) fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut ix = 0;
    while ix < bytes.len() {
        if bytes[ix] == b'%'
            && let Some(hex) = input.get(ix + 1..ix + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            ix += 3;
        } else {
            out.push(bytes[ix]);
            ix += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Escapes everything but unreserved characters, for embedding text in a
/// `data:` URL that Markdown can carry as a link target.
pub(crate) fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3);
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    // `super::*` also carries GPUI's `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn percent_escapes_decode_to_utf8() {
        assert_eq!(
            percent_decode("my%20notes/%E5%9B%BE.png"),
            "my notes/图.png"
        );
        assert_eq!(percent_decode("100%.png"), "100%.png");
    }

    #[test]
    fn an_address_names_a_file_however_it_is_written() {
        let folder = Path::new("/notes");
        let at = |address| local_path(address, Some(folder));
        assert_eq!(at("assets/a.png"), Some("/notes/assets/a.png".into()));
        assert_eq!(at("/pictures/a.png"), Some("/pictures/a.png".into()));
        assert_eq!(
            at("file:///pictures/a%20b.png"),
            Some("/pictures/a b.png".into())
        );
        assert_eq!(
            at("file://localhost/pictures/a.png"),
            Some("/pictures/a.png".into())
        );
        // From the user's own folder, and only where the path begins there.
        let home = std::env::home_dir().expect("a home folder");
        assert_eq!(at("~/Desktop/a.png"), Some(home.join("Desktop/a.png")));
        assert_eq!(at("~a.png"), Some("/notes/~a.png".into()));
        assert_eq!(at("a/~/b.png"), Some("/notes/a/~/b.png".into()));
        // Not files.
        assert_eq!(at("https://example.com/a.png"), None);
        assert_eq!(at("data:image/png;base64,AAAA"), None);
        assert_eq!(at("#heading"), None);
    }

    #[test]
    fn percent_encoding_round_trips() {
        let svg = "<svg width='20'>图</svg>";
        let encoded = percent_encode(svg);
        assert!(
            encoded
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b))
        );
        assert_eq!(percent_decode(&encoded), svg);
    }

    #[test]
    fn data_urls_decode_in_both_encodings() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='2' height='2'/>";
        let plain = decode_data_image(&format!("data:image/svg+xml;utf8,{}", percent_encode(svg)))
            .expect("a percent-encoded SVG decodes");
        assert_eq!(plain.format(), ImageFormat::Svg);
        assert_eq!(plain.bytes(), svg.as_bytes());

        // The eight-byte PNG signature, base64-encoded.
        let png = decode_data_image("data:image/png;base64,iVBORw0KGgo=").unwrap();
        assert_eq!(png.format(), ImageFormat::Png);
        assert_eq!(png.bytes(), b"\x89PNG\r\n\x1a\n");

        assert!(decode_data_image("data:text/plain,hello").is_none());
        assert!(decode_data_image("data:image/png;base64,***").is_none());
    }
}
