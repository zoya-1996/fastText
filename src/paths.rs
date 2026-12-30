//! A file as the system names it, for this app to keep, to compare and to
//! show.
//!
//! `Path::canonicalize` answers on Windows with the verbatim form of a
//! path, `\\?\C:\Users\…`: a mark that has the system take the path as it
//! is written, without reading it. The app keeps a document by its
//! canonical path, so that form was what the title bar and the tooltips
//! showed the first time the app was run on Windows, and the user asked
//! why the path was garbled. It is also read differently from any other
//! path: `/` is no separator in it and `..` no way up, so what Markdown
//! writes beside a document, `assets/a.png`, joined to such a path, names
//! no file.
//!
//! [`canonical`] is `canonicalize` without that mark, wherever the path
//! says the same without it. Nothing else in the app asks the system for
//! a canonical path: two paths of one file are told to be the same by
//! comparing what this answers for each.

use std::{
    io,
    path::{Path, PathBuf},
};

/// The mark of a verbatim path.
const VERBATIM: &str = r"\\?\";
/// How long a path may be for Windows to read it without that mark, its
/// closing zero counted: `MAX_PATH`.
const LONGEST_PLAIN: usize = 260;

/// `path` as the system names the file it leads to: links followed, the
/// case of each name as it is kept, and on Windows without the verbatim
/// mark where the path does without it.
pub fn canonical(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize().map(|path| plain(&path))
}

/// `path` without the verbatim mark, if it has one and says the same
/// without it.
fn plain(path: &Path) -> PathBuf {
    match path.to_str().and_then(unmarked) {
        Some(plain) => PathBuf::from(plain),
        None => path.to_path_buf(),
    }
}

/// What a verbatim path says without its mark: `\\?\C:\notes\a.md` is
/// `C:\notes\a.md`, and `\\?\UNC\server\share\a.md` is
/// `\\server\share\a.md`. `None` for a path that has no such mark, and for
/// one that needs it: too long to be read without, or with a name in it
/// that Windows reads as something else when it does read the path, a
/// device (`NUL`, `COM1`) or a name ending in a dot or a space.
fn unmarked(path: &str) -> Option<String> {
    let rest = path.strip_prefix(VERBATIM)?;
    let (plain, names) = match rest.strip_prefix(r"UNC\") {
        Some(shared) => (format!(r"\\{shared}"), shared),
        None => {
            let drive = rest.as_bytes();
            let on_a_drive = drive.len() >= 3
                && drive[0].is_ascii_alphabetic()
                && drive[1] == b':'
                && drive[2] == b'\\';
            if !on_a_drive {
                // A volume by its id, or a device: only ever written so.
                return None;
            }
            (rest.to_string(), &rest[3..])
        }
    };
    if plain.encode_utf16().count() >= LONGEST_PLAIN {
        return None;
    }
    let mut names = names.split('\\').peekable();
    while let Some(name) = names.next() {
        // A path may end in a separator, the root of a drive does.
        let last = names.peek().is_none();
        if (name.is_empty() && !last) || is_read_otherwise(name) {
            return None;
        }
    }
    Some(plain)
}

/// Whether Windows, reading a path, takes `name` for something other than
/// the file or folder so named.
fn is_read_otherwise(name: &str) -> bool {
    if name.ends_with(['.', ' ']) || name.contains('/') {
        return true;
    }
    // A device is one whatever is written after its name: `NUL.md`.
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let stem = stem.to_ascii_uppercase();
    let numbered = |device: &str| {
        stem.strip_prefix(device).is_some_and(|number| {
            matches!(number, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
                || matches!(number, "¹" | "²" | "³")
        })
    };
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || numbered("COM")
        || numbered("LPT")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first run on Windows showed `\\?\C:\Users\…\Desktop` in the
    /// title bar and in the tooltip of the document's name.
    #[test]
    fn a_path_is_kept_without_the_verbatim_mark() {
        assert_eq!(
            unmarked(r"\\?\C:\Users\ming\Desktop\笔记.md").as_deref(),
            Some(r"C:\Users\ming\Desktop\笔记.md")
        );
        assert_eq!(unmarked(r"\\?\d:\notes").as_deref(), Some(r"d:\notes"));
        assert_eq!(unmarked(r"\\?\C:\").as_deref(), Some(r"C:\"));
        // On a shared folder.
        assert_eq!(
            unmarked(r"\\?\UNC\nas\share\notes\a.md").as_deref(),
            Some(r"\\nas\share\notes\a.md")
        );
        assert_eq!(
            plain(Path::new(r"\\?\C:\Users\ming\Desktop")),
            PathBuf::from(r"C:\Users\ming\Desktop")
        );
    }

    #[test]
    fn a_path_without_the_mark_is_left_as_it_is() {
        for path in [r"C:\notes\a.md", r"\\nas\share\a.md", "/Users/ming/notes", "notes/a.md"] {
            assert_eq!(unmarked(path), None, "{path}");
            assert_eq!(plain(Path::new(path)), PathBuf::from(path));
        }
    }

    #[test]
    fn a_path_that_needs_the_mark_keeps_it() {
        // Too long to be read without it.
        let long = format!(r"\\?\C:\notes\{}.md", "长".repeat(260));
        assert_eq!(unmarked(&long), None);
        let fits = format!(r"\\?\C:\{}", "a".repeat(LONGEST_PLAIN - 4));
        assert_eq!(unmarked(&fits).map(|path| path.len()), Some(LONGEST_PLAIN - 1));
        let one_more = format!(r"\\?\C:\{}", "a".repeat(LONGEST_PLAIN - 3));
        assert_eq!(unmarked(&one_more), None);
        // Names that are read as something else without it.
        for path in [
            r"\\?\C:\notes\NUL",
            r"\\?\C:\notes\nul.md",
            r"\\?\C:\notes\Aux\a.md",
            r"\\?\C:\notes\COM1",
            r"\\?\C:\notes\lpt9.txt",
            r"\\?\C:\notes\a.",
            r"\\?\C:\notes\a \b.md",
            r"\\?\C:\notes\\a.md",
            r"\\?\C:\notes\a/b.md",
        ] {
            assert_eq!(unmarked(path), None, "{path}");
            assert_eq!(plain(Path::new(path)), PathBuf::from(path));
        }
        // And names that only look like those are plain names.
        for path in [r"\\?\C:\notes\COM10", r"\\?\C:\notes\console.md", r"\\?\C:\notes\a.b\c"] {
            assert!(unmarked(path).is_some(), "{path}");
        }
        // No drive and no share: a volume by its id, a device.
        assert_eq!(
            unmarked(r"\\?\Volume{b75e2c83-0000-0000-0000-602f00000000}\a.md"),
            None
        );
        assert_eq!(unmarked(r"\\?\GLOBALROOT\Device\a"), None);
    }

    #[test]
    fn a_file_is_named_as_the_system_names_it() {
        let folder = std::env::temp_dir();
        assert_eq!(canonical(&folder).unwrap(), plain(&folder.canonicalize().unwrap()));
        assert!(canonical(&folder.join("fasttext-no-such-file")).is_err());
    }

    /// Nothing else asks the system for a canonical path: a path got by
    /// `canonicalize` itself has the mark on Windows, and is no longer the
    /// same as one got here for the same file.
    #[test]
    fn nothing_else_in_the_app_canonicalizes() {
        fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    sources(&path, found);
                } else if path.extension().is_some_and(|extension| extension == "rs") {
                    found.push(path);
                }
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&root, &mut files);
        assert!(files.len() > 20, "the sources are read: {}", files.len());
        let call = ["canonical", "ize"].concat();
        let others: Vec<_> = files
            .iter()
            .filter(|file| file.file_name().is_some_and(|name| name != "paths.rs"))
            .filter(|file| std::fs::read_to_string(file).unwrap().contains(&call))
            .collect();
        assert!(
            others.is_empty(),
            "these ask the system themselves, and are to ask `paths::canonical`: {others:?}"
        );
    }
}
