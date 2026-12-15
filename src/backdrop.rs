//! The picture a user chose as the wallpaper of their documents: the copy
//! the app keeps of it, and a softened version of it. The picture may be a
//! video, of which a still is kept as well.
//!
//! The wallpaper shows the whole picture, fitted into the page rather than
//! cut to it. A picture seldom has the shape of the page, so it leaves bands
//! of the page beside it; those are filled with the softened version, the
//! picture blurred until only its colors are left, which continues it to the
//! edges without repeating or stretching anything recognizable.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use crate::video;

/// The kinds of still or animated picture that can be chosen. Videos can be
/// too; see [`video::EXTENSIONS`].
pub const EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "bmp"];

/// What the copies of chosen pictures are named with.
const PREFIX: &str = "editing-background-";

/// The longer side of the softened picture, in pixels. It is drawn many
/// times this size; being blurred, it has no detail to lose.
const SOFT_SIZE: u32 = 96;

/// How far the blur reaches, in pixels of the softened picture: far enough
/// that shapes dissolve into fields of color.
const SOFT_BLUR: f32 = 9.;

/// Copies the picture at `source` into `directory`, makes its softened
/// version beside the copy, and returns where the copy is. The app keeps
/// its own copy so that the background stays when the file it was chosen
/// from is moved or deleted.
///
/// Every copy gets a name of its own: a picture is cached by its path, and
/// a new one under an old name would go on showing the old one.
pub fn store(source: &Path, directory: &Path) -> Result<PathBuf> {
    let extension = source
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_lowercase)
        .filter(|extension| {
            EXTENSIONS.contains(&extension.as_str())
                || video::EXTENSIONS.contains(&extension.as_str())
        })
        .with_context(|| {
            format!(
                "{} 不是可以用作背景的图片或视频（支持 {}，以及 H.264 编码的 {}）",
                source.display(),
                EXTENSIONS.join("、"),
                video::EXTENSIONS.join("、")
            )
        })?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let stored = directory.join(format!("{PREFIX}{stamp}.{extension}"));
    std::fs::create_dir_all(directory)?;
    std::fs::copy(source, &stored).with_context(|| format!("无法读取 {}", source.display()))?;
    if let Err(error) = soften(&stored) {
        // A file that is no picture after all leaves nothing behind.
        _ = std::fs::remove_file(&stored);
        return Err(error);
    }
    Ok(stored)
}

/// Where the softened version of the stored picture `stored` is.
pub fn soft_path(stored: &Path) -> PathBuf {
    stored.with_extension("soft.png")
}

/// A picture of the stored picture that does not move: itself, or for a
/// video the still kept of its first picture. It stands for the video where
/// it is shown small, and until its first picture has been decoded.
pub fn still_path(stored: &Path) -> PathBuf {
    if video::is_video(stored) {
        stored.with_extension("still.png")
    } else {
        stored.to_path_buf()
    }
}

/// Makes the softened version of the stored picture, and returns where it
/// is: the picture scaled down and blurred until only its colors are left.
/// Of a video the first picture is softened, and kept as a still as well.
pub fn soften(stored: &Path) -> Result<PathBuf> {
    let picture = if video::is_video(stored) {
        let first = video::first_frame(stored)?;
        let still = still_path(stored);
        first
            .save_with_format(&still, image::ImageFormat::Png)
            .with_context(|| format!("无法写入 {}", still.display()))?;
        image::DynamicImage::ImageRgba8(first)
    } else {
        image::open(stored).with_context(|| format!("无法把 {} 当作图片打开", stored.display()))?
    };
    let small = picture.thumbnail(SOFT_SIZE, SOFT_SIZE).to_rgba8();
    let soft = image::imageops::blur(&small, SOFT_BLUR);
    let path = soft_path(stored);
    soft.save_with_format(&path, image::ImageFormat::Png)
        .with_context(|| format!("无法写入 {}", path.display()))?;
    Ok(path)
}

/// Deletes a copy made by [`store`] and its softened version. Any other
/// file is left alone, whatever the settings say.
pub fn remove(stored: &Path) {
    let is_a_copy = stored
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(PREFIX));
    if is_a_copy {
        _ = std::fs::remove_file(soft_path(stored));
        if video::is_video(stored) {
            _ = std::fs::remove_file(still_path(stored));
        }
        _ = std::fs::remove_file(stored);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("fasttext-backdrop-{name}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    /// A picture with a hard edge down the middle: black, then white.
    fn two_tone(path: &Path) {
        let picture = image::RgbaImage::from_fn(400, 200, |x, _| {
            if x < 200 {
                image::Rgba([0, 0, 0, 255])
            } else {
                image::Rgba([255, 255, 255, 255])
            }
        });
        picture.save(path).unwrap();
    }

    #[test]
    fn a_stored_picture_comes_with_a_softened_one_and_both_go_together() {
        let directory = scratch("store");
        let source = directory.join("chosen.PNG");
        two_tone(&source);
        let kept = directory.join("kept");

        let stored = store(&source, &kept).unwrap();
        assert_eq!(stored.parent(), Some(kept.as_path()));
        assert_eq!(
            std::fs::read(&stored).unwrap(),
            std::fs::read(&source).unwrap()
        );
        let soft = soft_path(&stored);
        assert!(soft.is_file());

        // The softened one is small, keeps the shape, and has no hard edge
        // left: next to the middle, neither black nor white.
        let soft_picture = image::open(&soft).unwrap().to_rgba8();
        assert_eq!(soft_picture.dimensions(), (SOFT_SIZE, SOFT_SIZE / 2));
        let beside_the_edge = soft_picture.get_pixel(SOFT_SIZE / 2 - 3, SOFT_SIZE / 4)[0];
        assert!((40..=215).contains(&beside_the_edge), "{beside_the_edge}");
        // Far from the edge the colors are what they were.
        assert!(soft_picture.get_pixel(2, SOFT_SIZE / 4)[0] < 40);
        assert!(soft_picture.get_pixel(SOFT_SIZE - 3, SOFT_SIZE / 4)[0] > 215);

        remove(&stored);
        assert!(!stored.exists() && !soft.exists());
        // The file it was chosen from is not the app's to delete.
        remove(&source);
        assert!(source.exists());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_moving_picture_is_kept_as_it_is() {
        use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};

        let directory = scratch("moving");
        let source = directory.join("moving.gif");
        let frame = |shade: u8| {
            Frame::from_parts(
                RgbaImage::from_pixel(32, 24, Rgba([shade, 40, 200, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(100, 1),
            )
        };
        let mut encoder = GifEncoder::new(std::fs::File::create(&source).unwrap());
        encoder
            .encode_frames([frame(20), frame(120), frame(220)])
            .unwrap();
        drop(encoder);

        // The copy is the file itself, every frame of it; only the softened
        // version, which fills the page around it, is a single still.
        let stored = store(&source, &directory.join("kept")).unwrap();
        assert_eq!(stored.extension().unwrap(), "gif");
        assert_eq!(
            std::fs::read(&stored).unwrap(),
            std::fs::read(&source).unwrap()
        );
        let frames = {
            use image::AnimationDecoder as _;
            let file = std::io::BufReader::new(std::fs::File::open(&stored).unwrap());
            image::codecs::gif::GifDecoder::new(file)
                .unwrap()
                .into_frames()
                .count()
        };
        assert_eq!(frames, 3);
        assert!(soft_path(&stored).is_file());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn what_is_no_picture_is_refused_and_leaves_nothing() {
        let directory = scratch("refuse");
        let kept = directory.join("kept");

        let note = directory.join("note.md");
        std::fs::write(&note, "text").unwrap();
        assert!(store(&note, &kept).is_err());

        // Named like a picture, but not one.
        let fake = directory.join("fake.png");
        std::fs::write(&fake, "text").unwrap();
        assert!(store(&fake, &kept).is_err());

        // A film is not a picture; the app has nothing to play one with.
        let film = directory.join("film.mp4");
        std::fs::write(&film, "not really a film").unwrap();
        assert!(store(&film, &kept).is_err());
        let left: Vec<_> = std::fs::read_dir(&kept)
            .map(|entries| entries.flatten().collect())
            .unwrap_or_default();
        assert!(left.is_empty(), "{left:?}");
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_video_is_kept_with_a_still_and_a_softened_picture_of_its_start() {
        let directory = scratch("video");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/video/colors.mov");

        let stored = store(&source, &directory.join("kept")).unwrap();
        assert_eq!(stored.extension().unwrap(), "mov");
        assert_eq!(
            std::fs::read(&stored).unwrap(),
            std::fs::read(&source).unwrap()
        );
        // The video starts red, and so are both pictures made of it.
        let still = image::open(still_path(&stored)).unwrap().to_rgba8();
        assert_eq!(still.dimensions(), (64, 48));
        for picture in [still, image::open(soft_path(&stored)).unwrap().to_rgba8()] {
            let middle = picture
                .get_pixel(picture.width() / 2, picture.height() / 2)
                .0;
            assert!(
                middle[0] > 150 && middle[1] < 80 && middle[2] < 80,
                "{middle:?}"
            );
        }
        // A picture that is none stands for itself.
        assert_eq!(still_path(Path::new("/a/b.png")), Path::new("/a/b.png"));

        remove(&stored);
        let left: Vec<_> = std::fs::read_dir(directory.join("kept"))
            .unwrap()
            .flatten()
            .collect();
        assert!(left.is_empty(), "{left:?}");

        // A video the app cannot play is refused, and nothing of it is kept.
        let hevc = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/video/hevc.mp4");
        let refused = store(&hevc, &directory.join("refused")).unwrap_err();
        assert!(format!("{refused:#}").contains("H.264"), "{refused:#}");
        let left: Vec<_> = std::fs::read_dir(directory.join("refused"))
            .unwrap()
            .flatten()
            .collect();
        assert!(left.is_empty(), "{left:?}");
        std::fs::remove_dir_all(directory).unwrap();
    }
}
