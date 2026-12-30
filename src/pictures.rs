//! Pictures put into a document: where a copy of one is kept, what the
//! document calls it, and handing one to a command that puts it online.
//!
//! Nothing here knows of windows or documents; what does, in
//! `workspace/pictures.rs`, calls these off the main thread.

use std::{
    cell::RefCell,
    io,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context as _, Result, bail};

pub use crate::settings::DEFAULT_IMAGE_FOLDER_NAME as DEFAULT_FOLDER_NAME;
use crate::settings::ImagePlacement;

/// What files the views show as pictures, by the end of their names.
const EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp"];

/// Whether the file at `path` is one the views show as a picture.
pub fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// The one folder pictures are kept in for all documents, where the user
/// chose none.
pub fn default_folder() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join("Pictures").join("fastText"))
}

/// The name of the folder beside a document, as the user typed it: a name,
/// or a few of them one inside the other. Anything that would lead out of
/// the document's own folder is not taken, and the usual name stands in.
pub fn folder_name(typed: &str) -> &str {
    let typed = typed.trim().trim_matches(['/', '\\']);
    let stays_inside = !typed.is_empty()
        && !Path::new(typed).is_absolute()
        && typed
            .split(['/', '\\'])
            .all(|part| part != ".." && !part.is_empty());
    if stays_inside {
        typed
    } else {
        DEFAULT_FOLDER_NAME
    }
}

/// What the system calls where files thrown away are kept.
#[cfg(target_os = "windows")]
pub const TRASH_NAME: &str = "回收站";
#[cfg(not(target_os = "windows"))]
pub const TRASH_NAME: &str = "废纸篓";

thread_local! {
    // Asked for on the main thread only, as the settings file is. Per
    // thread, so that tests running side by side each keep their own.
    static TRASH_FOLDER: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Throws files away into `folder` from now on, instead of into the
/// system's trash. Tests and the snapshot tool call this first, on the
/// thread their window lives on, so that nothing of theirs ends up among
/// what the user threw away.
pub fn use_trash_folder(folder: PathBuf) {
    TRASH_FOLDER.with(|trash| *trash.borrow_mut() = Some(folder));
}

/// Where a file that is thrown away goes.
#[derive(Debug, Clone)]
pub enum Trash {
    /// Where the system keeps what was thrown away, to be taken back from.
    System,
    /// A folder standing in for it.
    Folder(PathBuf),
}

impl Trash {
    /// Where files are thrown away to now. Asked on the main thread, for
    /// the work that is done off it.
    pub fn now() -> Self {
        TRASH_FOLDER.with(|trash| match trash.borrow().clone() {
            Some(folder) => Self::Folder(folder),
            None => Self::System,
        })
    }

    /// Moves the file at `file` there.
    pub fn take(&self, file: &Path) -> Result<()> {
        match self {
            Self::System => system_trash(file),
            Self::Folder(folder) => {
                let name = file.file_name().context("没有文件名")?;
                std::fs::create_dir_all(folder)?;
                std::fs::rename(file, folder.join(name))?;
                Ok(())
            }
        }
    }
}

/// On macOS through the file manager and not by asking Finder to: Finder
/// has to be allowed to be told, which the system asks the user about, in
/// the name of an app that only wanted to put a picture away. The price is
/// that on some versions of the system the trash does not offer to put the
/// file back, and it has to be dragged out.
#[cfg(target_os = "macos")]
fn system_trash(file: &Path) -> Result<()> {
    use trash::macos::{DeleteMethod, TrashContextExtMacos as _};

    let mut trash = trash::TrashContext::default();
    trash.set_delete_method(DeleteMethod::NsFileManager);
    trash.delete(file)?;
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn system_trash(file: &Path) -> Result<()> {
    trash::delete(file)?;
    Ok(())
}

/// Whether `file` is in one of the folders copies of pictures are kept in:
/// the one beside the document at `document`, named `beside`, or the one for
/// all documents, `chosen` or the usual. A file anywhere else is one the
/// user has for itself, which the document only points to.
pub fn is_a_copy(
    file: &Path,
    document: Option<&Path>,
    beside: &str,
    chosen: Option<&Path>,
) -> bool {
    let beside = document
        .and_then(Path::parent)
        .map(|folder| folder.join(folder_name(beside)));
    let shared = chosen.map(Path::to_path_buf).or_else(default_folder);
    [beside, shared]
        .into_iter()
        .flatten()
        .any(|folder| file.starts_with(folder))
}

/// The folder a copy of a picture put into the document at `document`
/// goes to, or `None` where the picture is left where it is: when that was
/// asked for, when it is uploaded instead, and for a document that has no
/// file yet to be beside.
pub fn folder_for(
    placement: ImagePlacement,
    document: Option<&Path>,
    beside: &str,
    chosen: Option<&Path>,
) -> Option<PathBuf> {
    match placement {
        ImagePlacement::Keep | ImagePlacement::Upload => None,
        ImagePlacement::BesideDocument => document
            .and_then(Path::parent)
            .map(|folder| folder.join(folder_name(beside))),
        ImagePlacement::Folder => chosen.map(Path::to_path_buf).or_else(default_folder),
    }
}

/// What a document would read for a picture called `图片.png` put into it
/// with these settings: shown where the settings are chosen, so that what
/// a choice does is seen and not only told.
pub fn sample_link(placement: ImagePlacement, beside: &str, chosen: Option<&Path>) -> String {
    const NAME: &str = "图片.png";
    let address = match placement {
        // Wherever it was; the folder downloads go to stands for that.
        ImagePlacement::Keep => std::env::home_dir()
            .map(|home| link_to(&home.join("Downloads").join(NAME), None))
            .unwrap_or_else(|| NAME.to_string()),
        ImagePlacement::BesideDocument => {
            format!("{}/{NAME}", folder_name(beside).replace('\\', "/"))
        }
        ImagePlacement::Folder => chosen
            .map(Path::to_path_buf)
            .or_else(default_folder)
            .map(|folder| link_to(&folder.join(NAME), None))
            .unwrap_or_else(|| NAME.to_string()),
        ImagePlacement::Upload => format!("https://图床的地址/{NAME}"),
    };
    format!("![]({address})")
}

/// Keeps a copy of the file at `source` in `folder`, and answers where it
/// is. A picture that is in the folder already is left as it is; a
/// different one of the same name does not lose its place, and the copy
/// gets a number after its name.
pub fn keep_copy(source: &Path, folder: &Path) -> io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let same_folder = match (
        source.parent().map(crate::paths::canonical),
        crate::paths::canonical(folder),
    ) {
        (Some(Ok(from)), Ok(to)) => from == to,
        _ => false,
    };
    if same_folder {
        return Ok(source.to_path_buf());
    }
    let bytes = std::fs::read(source)?;
    let name = source
        .file_name()
        .ok_or_else(|| io::Error::other("the picture has no name"))?;
    keep(&bytes, Path::new(name), folder)
}

/// Keeps `bytes`, a picture that came without a file, in `folder` under
/// `name`.
pub fn keep_bytes(bytes: &[u8], name: &str, folder: &Path) -> io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    keep(bytes, Path::new(name), folder)
}

fn keep(bytes: &[u8], name: &Path, folder: &Path) -> io::Result<PathBuf> {
    let stem = name
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "picture".into());
    let extension = name
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    for number in 0.. {
        let candidate = if number == 0 {
            folder.join(format!("{stem}{extension}"))
        } else {
            folder.join(format!("{stem}-{number}{extension}"))
        };
        match std::fs::read(&candidate) {
            // The same picture, put in before.
            Ok(there) if there == bytes => return Ok(candidate),
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                std::fs::write(&candidate, bytes)?;
                return Ok(candidate);
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!("the numbers do not run out")
}

/// What the document at `document` calls the picture at `picture` in a
/// link: the way to it from the document's own folder where it is in there,
/// which keeps working when the two are moved together, and its whole path
/// otherwise. Written with `/` whatever the system, and with what would end
/// a link's address spelled out.
pub fn link_to(picture: &Path, document: Option<&Path>) -> String {
    let folder = document.and_then(Path::parent);
    let from_folder = folder.and_then(|folder| {
        picture
            .strip_prefix(folder)
            .ok()
            .map(Path::to_path_buf)
            .or_else(|| {
                // The same folder, named another way: through a link, say.
                let folder = crate::paths::canonical(folder).ok()?;
                let name = picture.file_name()?;
                let whole = crate::paths::canonical(picture.parent()?).ok()?.join(name);
                whole.strip_prefix(&folder).ok().map(Path::to_path_buf)
            })
    });
    let shown = from_folder.unwrap_or_else(|| picture.to_path_buf());
    let written = shown
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .fold(String::new(), |mut written, part| {
            // The root of an absolute path is its own separator.
            if !written.is_empty() && !written.ends_with(['/', '\\']) {
                written.push('/');
            }
            written.push_str(&part);
            written
        });
    escape(&written.replace('\\', "/"))
}

/// Spells out what cannot stand in the address of a Markdown link as it is.
fn escape(address: &str) -> String {
    let mut escaped = String::with_capacity(address.len());
    for character in address.chars() {
        match character {
            ' ' => escaped.push_str("%20"),
            '(' => escaped.push_str("%28"),
            ')' => escaped.push_str("%29"),
            '<' => escaped.push_str("%3C"),
            '>' => escaped.push_str("%3E"),
            '%' => escaped.push_str("%25"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// The name of a picture as a document shows it where the picture cannot
/// be: its file's name without what follows the last dot.
pub fn title_of(picture: &Path) -> String {
    picture
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
        .replace(['[', ']'], "")
}

/// Hands the picture at `picture` to `command`, which puts it online, and
/// answers the address it is at then.
///
/// The command is run by the system's shell with the picture's path after
/// it, as the uploaders made for this are (`picgo upload`, `upic -u`). The
/// address is the last one in what it prints: they say other things first.
pub fn upload(command: &str, picture: &Path) -> Result<String> {
    let command = command.trim();
    if command.is_empty() {
        bail!("还没有填上传命令");
    }
    let output = shell(command, picture)
        .output()
        .with_context(|| format!("“{command}”运行不起来"))?;
    let printed = String::from_utf8_lossy(&output.stdout);
    let address = printed
        .split_whitespace()
        .rev()
        .find(|word| word.starts_with("https://") || word.starts_with("http://"));
    match address {
        Some(address) if output.status.success() => Ok(address.to_string()),
        _ => {
            let said = String::from_utf8_lossy(&output.stderr);
            let said = said.trim().lines().last().unwrap_or_default();
            if said.is_empty() {
                bail!("上传命令没有给出图片的网址");
            }
            bail!("上传命令没有给出图片的网址：{said}");
        }
    }
}

/// The shell running `command` with `picture` after it. The path is handed
/// over as an argument of its own, never written into the command: a name
/// with a space or a quote in it is still one name.
#[cfg(not(target_os = "windows"))]
fn shell(command: &str, picture: &Path) -> Command {
    let mut shell = Command::new("sh");
    shell
        .arg("-c")
        .arg(format!("{command} \"$1\""))
        .arg("sh")
        .arg(picture);
    shell
}

#[cfg(target_os = "windows")]
fn shell(command: &str, picture: &Path) -> Command {
    let mut shell = Command::new("cmd");
    shell.arg("/C").arg(command).arg(picture);
    shell
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_show_what_a_document_would_read() {
        // Beside the document: the way from the document, by the name the
        // folder is given; a name that would lead out of it is not taken.
        assert_eq!(
            sample_link(ImagePlacement::BesideDocument, "assets", None),
            "![](assets/图片.png)"
        );
        assert_eq!(
            sample_link(ImagePlacement::BesideDocument, " 图/2026 ", None),
            "![](图/2026/图片.png)"
        );
        assert_eq!(
            sample_link(ImagePlacement::BesideDocument, "../elsewhere", None),
            format!("![]({DEFAULT_FOLDER_NAME}/图片.png)")
        );
        // One folder for all: its whole path, the usual one where none
        // was chosen.
        let chosen = Path::new("/pictures/of mine");
        let shown = sample_link(ImagePlacement::Folder, "assets", Some(chosen));
        assert_eq!(
            shown,
            format!("![]({})", link_to(&chosen.join("图片.png"), None))
        );
        let usual = default_folder().unwrap();
        assert_eq!(
            sample_link(ImagePlacement::Folder, "assets", None),
            format!("![]({})", link_to(&usual.join("图片.png"), None))
        );
        // Left where it is, it is a path on this machine; uploaded, an
        // address on the network.
        assert!(sample_link(ImagePlacement::Keep, "assets", None).ends_with("/图片.png)"));
        assert!(sample_link(ImagePlacement::Upload, "assets", None).starts_with("![](https://"));
    }

    /// A folder of its own under the system's, emptied before and after.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("fasttext-pictures-{name}"));
            _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self(crate::paths::canonical(&folder).unwrap())
        }

        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn pictures_are_told_by_the_end_of_their_names() {
        assert!(is_picture(Path::new("a.png")));
        assert!(is_picture(Path::new("/x/photo.JPG")));
        assert!(is_picture(Path::new("drawing.svg")));
        assert!(!is_picture(Path::new("note.md")));
        assert!(!is_picture(Path::new("png")));
        assert!(!is_picture(Path::new("movie.mp4")));
    }

    #[test]
    fn where_a_copy_goes_follows_what_was_asked() {
        let document = Path::new("/notes/trip/day1.md");
        let folder = |placement, document| folder_for(placement, document, "assets", None);
        assert_eq!(folder(ImagePlacement::Keep, Some(document)), None);
        assert_eq!(folder(ImagePlacement::Upload, Some(document)), None);
        assert_eq!(
            folder(ImagePlacement::BesideDocument, Some(document)),
            Some(PathBuf::from("/notes/trip/assets"))
        );
        // A document without a file has nothing to be beside.
        assert_eq!(folder(ImagePlacement::BesideDocument, None), None);
        // The one folder for all is the same wherever the document is.
        assert_eq!(
            folder_for(
                ImagePlacement::Folder,
                None,
                "assets",
                Some(Path::new("/pictures"))
            ),
            Some(PathBuf::from("/pictures"))
        );
        assert_eq!(
            folder(ImagePlacement::Folder, Some(document)),
            default_folder()
        );
    }

    #[test]
    fn a_file_thrown_away_goes_to_the_folder_that_stands_in_for_the_trash() {
        let scratch = Scratch::new("trash");
        let picture = scratch.file("notes/assets/a.png", b"picture");
        // Nothing was said yet: it would go to the system's.
        assert!(matches!(Trash::now(), Trash::System));
        use_trash_folder(scratch.0.join("trash"));
        let trash = Trash::now();
        trash.take(&picture).unwrap();
        assert!(!picture.exists());
        assert_eq!(
            std::fs::read(scratch.0.join("trash/a.png")).unwrap(),
            b"picture"
        );
        // What is not there cannot be thrown away, and that is said.
        assert!(trash.take(&picture).is_err());
    }

    /// Moves a file into the trash the system really has, so it is not run
    /// with the rest: `cargo test --lib -- --ignored the_systems_own_trash`.
    /// What it throws away is an empty file named for this test.
    #[test]
    #[ignore = "puts a file into the user's trash"]
    fn the_systems_own_trash_takes_a_file() {
        let scratch = Scratch::new("system-trash");
        let file = scratch.file("fasttext-trash-check.png", b"");
        Trash::System.take(&file).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn a_copy_is_told_from_a_file_the_user_keeps() {
        let document = Path::new("/notes/a.md");
        let copy = |file: &str| is_a_copy(Path::new(file), Some(document), "assets", None);
        assert!(copy("/notes/assets/a.png"));
        assert!(copy("/notes/assets/2026/a.png"));
        // Beside the document, but not in the folder copies go to.
        assert!(!copy("/notes/a.png"));
        assert!(!copy("/Users/me/Desktop/a.png"));
        // The folder as the settings name it.
        assert!(is_a_copy(
            Path::new("/notes/图/a.png"),
            Some(document),
            "图",
            None
        ));
        assert!(is_a_copy(
            Path::new("/pictures/a.png"),
            None,
            "assets",
            Some(Path::new("/pictures"))
        ));
        let usual = default_folder().expect("a home folder").join("a.png");
        assert!(is_a_copy(&usual, None, "assets", None));
    }

    #[test]
    fn the_folder_beside_a_document_stays_beside_it() {
        assert_eq!(folder_name("images"), "images");
        assert_eq!(folder_name("  附件 "), "附件");
        assert_eq!(folder_name("media/2026"), "media/2026");
        assert_eq!(folder_name("/media/"), "media");
        for leaves in ["", "  ", "..", "../up", "a/../../b", "a//b"] {
            assert_eq!(folder_name(leaves), DEFAULT_FOLDER_NAME, "{leaves:?}");
        }
    }

    #[test]
    fn a_copy_keeps_its_name_unless_another_picture_has_it() {
        let scratch = Scratch::new("copies");
        let folder = scratch.0.join("note").join("assets");
        let first = scratch.file("from/a.png", b"one");
        let kept = keep_copy(&first, &folder).unwrap();
        assert_eq!(kept, folder.join("a.png"));
        assert_eq!(std::fs::read(&kept).unwrap(), b"one");
        // The same picture again is the copy there is.
        assert_eq!(keep_copy(&first, &folder).unwrap(), kept);
        // Another of the same name gets a number, and the first is left.
        let second = scratch.file("elsewhere/a.png", b"two");
        let numbered = keep_copy(&second, &folder).unwrap();
        assert_eq!(numbered, folder.join("a-1.png"));
        assert_eq!(std::fs::read(&kept).unwrap(), b"one");
        assert_eq!(std::fs::read(&numbered).unwrap(), b"two");
        // One that is in the folder already is not copied onto itself.
        assert_eq!(keep_copy(&kept, &folder).unwrap(), kept);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
        // A picture that came without a file is kept under the name given.
        let pasted = keep_bytes(b"three", "pasted.png", &folder).unwrap();
        assert_eq!(pasted, folder.join("pasted.png"));
        assert_eq!(
            keep_bytes(b"four", "pasted.png", &folder).unwrap(),
            folder.join("pasted-1.png")
        );
    }

    #[test]
    fn a_picture_is_called_by_the_way_to_it_from_the_document() {
        let scratch = Scratch::new("links");
        let document = scratch.file("note.md", b"");
        let beside = scratch.file("assets/a b (1).png", b"x");
        assert_eq!(
            link_to(&beside, Some(&document)),
            "assets/a%20b%20%281%29.png"
        );
        let deeper = scratch.file("assets/2026/图.png", b"x");
        assert_eq!(link_to(&deeper, Some(&document)), "assets/2026/图.png");
        // Elsewhere, or with no document to start from, it is the whole path.
        let other = Scratch::new("links-elsewhere");
        let elsewhere = other.file("c.png", b"x");
        let whole = link_to(&elsewhere, Some(&document));
        assert!(
            whole.starts_with('/') && whole.ends_with("/c.png"),
            "{whole}"
        );
        assert_eq!(link_to(&elsewhere, None), whole);
        assert_eq!(title_of(&beside), "a b (1)");
        assert_eq!(title_of(Path::new("/x/[draft].png")), "draft");
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn an_upload_command_is_given_the_picture_and_says_where_it_went() {
        let scratch = Scratch::new("upload");
        let picture = scratch.file("my picture.png", b"x");
        // The uploaders say other things before the address.
        let address = upload(
            "printf 'Upload Success:\\nhttps://img.example.com/%s\\n' done #",
            &picture,
        )
        .unwrap();
        assert_eq!(address, "https://img.example.com/done");
        // The path arrives as one argument, spaces and all.
        let echoed = upload("echo https://img.example.com/ok; test -f", &picture).unwrap();
        assert_eq!(echoed, "https://img.example.com/ok");
        // No address, a failure, or no command: each is said.
        let nothing = upload("echo no address here #", &picture).unwrap_err();
        assert!(
            nothing.to_string().contains("没有给出图片的网址"),
            "{nothing}"
        );
        let failed = upload(
            "echo https://img.example.com/x; echo 密钥不对 >&2; false #",
            &picture,
        )
        .unwrap_err();
        assert!(failed.to_string().contains("密钥不对"), "{failed}");
        assert!(upload("  ", &picture).is_err());
    }
}
