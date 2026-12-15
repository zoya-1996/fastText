//! Reading a folder off the disk for the sidebar: which of what it holds
//! is listed, in what order, and the names new files and folders are
//! given in it. No part of it draws anything.

use super::*;

/// What the files of a folder are listed by, and whether from the other
/// end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Order {
    pub by: FileSort,
    pub reversed: bool,
}

/// A Markdown file, or a directory that contains some.
pub(super) struct FileNode {
    pub(super) path: PathBuf,
    pub(super) name: String,
    /// When the file was made or last written to, where the list is by
    /// one of those.
    pub(super) time: Option<std::time::SystemTime>,
    /// `Some` for a directory.
    pub(super) children: Option<Vec<FileNode>>,
}

pub(super) const MARKDOWN_EXTENSIONS: [&str; 5] = ["md", "markdown", "mdown", "mkd", "mdx"];

/// How far a folder is read: this many folders down, and this many files in
/// all. A folder beyond that is listed and searched in part, and the
/// sidebar says so.
pub(in crate::workspace) const MAX_DEPTH: usize = 8;
pub(in crate::workspace) const MAX_ENTRIES: usize = 5000;

/// What reading a folder found.
pub(super) struct Scan {
    pub(super) nodes: Vec<FileNode>,
    /// Whether Markdown files were left out, for being too many or too far
    /// down.
    pub(super) partial: bool,
}

/// How much more of a folder may be read, and whether that ran out.
pub(super) struct Limits {
    pub(super) depth: usize,
    pub(super) files: usize,
    pub(super) exceeded: bool,
}

pub(crate) fn is_markdown_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            MARKDOWN_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

pub(super) fn scan_folder(root: &Path, order: Order) -> Scan {
    scan_within(root, MAX_DEPTH, MAX_ENTRIES, order)
}

pub(super) fn scan_within(root: &Path, depth: usize, files: usize, order: Order) -> Scan {
    let mut limits = Limits {
        depth,
        files,
        exceeded: false,
    };
    let nodes = scan_directory(root, 0, &mut limits, order);
    Scan {
        nodes,
        partial: limits.exceeded,
    }
}

/// The Markdown files below `root`, in the order the sidebar lists them,
/// and whether there are more that were left out.
pub(in crate::workspace) fn markdown_files(root: &Path) -> (Vec<PathBuf>, bool) {
    fn collect(nodes: Vec<FileNode>, files: &mut Vec<PathBuf>) {
        for node in nodes {
            match node.children {
                Some(children) => collect(children, files),
                None => files.push(node.path),
            }
        }
    }
    let mut files = Vec::new();
    let Scan { nodes, partial } = scan_folder(root, Order::default());
    collect(nodes, &mut files);
    (files, partial)
}

/// Whether a folder that is too far down to be read holds anything that
/// reading it might have listed: a Markdown file, or a folder of its own.
/// One look, not a search.
pub(super) fn may_hold_markdown(directory: &Path) -> bool {
    std::fs::read_dir(directory).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            !name.starts_with('.')
                && (is_markdown_file(&entry.path())
                    || entry.file_type().is_ok_and(|kind| kind.is_dir()))
        })
    })
}

/// Whether `directory` holds nothing, or nothing but hidden entries.
pub(super) fn is_empty_directory(directory: &Path) -> bool {
    std::fs::read_dir(directory).is_ok_and(|mut entries| {
        !entries.any(|entry| {
            entry.is_ok_and(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        })
    })
}

/// Lists Markdown files below `directory`, folders first, leaving out hidden
/// entries and directories without any Markdown in them. The files are in
/// `order`; the folders are by name, turned round with the files only where
/// those are by name too.
pub(super) fn scan_directory(
    directory: &Path,
    depth: usize,
    limits: &mut Limits,
    order: Order,
) -> Vec<FileNode> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut nodes = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || matches!(name.as_str(), "node_modules" | "target") {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if depth + 1 >= limits.depth {
                limits.exceeded |= may_hold_markdown(&path);
                continue;
            }
            let children = scan_directory(&path, depth + 1, limits, order);
            // A folder with nothing in it at all is listed too: it is where
            // notes are about to go, likely one just made here.
            if !children.is_empty() || is_empty_directory(&path) {
                nodes.push(FileNode {
                    path,
                    name,
                    time: None,
                    children: Some(children),
                });
            }
        } else if is_markdown_file(&path) {
            if limits.files == 0 {
                // One more than may be listed: the rest is not read.
                limits.exceeded = true;
                break;
            }
            limits.files -= 1;
            // Asked of the system only where the list goes by it.
            let time = match order.by {
                FileSort::Name => None,
                FileSort::Modified => entry.metadata().ok().and_then(|file| file.modified().ok()),
                FileSort::Created => entry
                    .metadata()
                    .ok()
                    .and_then(|file| file.created().or_else(|_| file.modified()).ok()),
            };
            nodes.push(FileNode {
                path,
                name,
                time,
                children: None,
            });
        }
    }
    nodes.sort_by(|a, b| {
        let by_name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
        let (a_is_folder, b_is_folder) = (a.children.is_some(), b.children.is_some());
        b_is_folder.cmp(&a_is_folder).then_with(|| {
            let within = if a_is_folder || order.by == FileSort::Name {
                by_name()
            } else {
                a.time.cmp(&b.time).then_with(by_name)
            };
            // Folders keep to their names while the files go by time.
            if order.reversed && (!a_is_folder || order.by == FileSort::Name) {
                within.reverse()
            } else {
                within
            }
        })
    });
    nodes
}

/// What an empty folder holds in the list: a line that says so, which
/// also makes the list take it for a folder, as it takes only what has
/// children for one.
pub(super) const EMPTY_FOLDER_MARK: &str = "\u{0}empty";

/// The entry of the list for `node`, open if its ID is in `open`.
pub(super) fn tree_item(node: FileNode, open: &HashSet<String>) -> TreeItem {
    let id = node.path.to_string_lossy().into_owned();
    let is_open = open.contains(&id);
    let item = TreeItem::new(id.clone(), node.name);
    match node.children {
        Some(children) if children.is_empty() => item
            .child(TreeItem::new(format!("{id}{EMPTY_FOLDER_MARK}"), "空文件夹").disabled(true))
            .expanded(is_open),
        Some(children) => item
            .children(children.into_iter().map(|child| tree_item(child, open)))
            .expanded(is_open),
        None => item,
    }
}

/// Where a new file or folder called `name` goes in `within`, or why it
/// cannot. A file is given the extension `.md` unless its name has one
/// of Markdown's already: the list shows nothing else.
pub(in crate::workspace) fn new_entry_path(
    within: &Path,
    name: &str,
    kind: NewEntry,
) -> Result<PathBuf, &'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Err("名字不能是空的");
    }
    // What no system takes in a name, so that the folder can be carried
    // from one to another.
    if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return Err("名字里不能有 / \\ : * ? \" < > |");
    }
    if name.starts_with('.') {
        return Err("以“.”开头的会被藏起来，列表里看不到");
    }
    let file_name = match kind {
        NewEntry::File if !is_markdown_file(Path::new(name)) => format!("{name}.md"),
        _ => name.to_string(),
    };
    let path = within.join(file_name);
    if path.symlink_metadata().is_ok() {
        return Err("这里已经有同名的文件或文件夹");
    }
    Ok(path)
}

/// A name for a new file or folder in `within` that nothing there has yet,
/// to offer in the field.
pub(super) fn free_name(within: &Path, kind: NewEntry) -> String {
    let base = match kind {
        NewEntry::File => "未命名",
        NewEntry::Folder => "新建文件夹",
    };
    (1..)
        .map(|n| match n {
            1 => base.to_string(),
            n => format!("{base} {n}"),
        })
        .find(|name| new_entry_path(within, name, kind).is_ok())
        .expect("some number is free")
}

/// Makes the empty file or folder at `path`, and nothing that is there
/// already.
pub(super) fn make_entry(path: &Path, kind: NewEntry) -> std::io::Result<()> {
    match kind {
        NewEntry::File => std::fs::File::options()
            .write(true)
            .create_new(true)
            .open(path)
            .map(drop),
        NewEntry::Folder => std::fs::create_dir(path),
    }
}

#[cfg(test)]
mod tests {
    // `super::*` also carries GPUI's `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn scan_lists_markdown_only_with_folders_first() {
        let root = std::env::temp_dir().join(format!("fasttext-scan-{}", std::process::id()));
        for dir in ["notes/deep", "empty", ".hidden", "node_modules/pkg"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        for file in [
            "b.md",
            "A.markdown",
            "image.png",
            "notes/deep/x.MD",
            ".hidden/secret.md",
            "node_modules/pkg/readme.md",
        ] {
            std::fs::write(root.join(file), "").unwrap();
        }

        std::fs::create_dir_all(root.join("pictures")).unwrap();
        std::fs::write(root.join("pictures/photo.png"), "").unwrap();

        let Scan { nodes, partial } = scan_folder(&root, Order::default());
        assert!(!partial);
        // A folder with nothing in it is listed, one of pictures is not.
        let names: Vec<_> = nodes.iter().map(|node| node.name.as_str()).collect();
        assert_eq!(names, ["empty", "notes", "A.markdown", "b.md"]);
        assert_eq!(nodes[0].children.as_ref().map(Vec::len), Some(0));
        let nodes = &nodes[1..];
        let deep = &nodes[0].children.as_ref().unwrap()[0];
        assert_eq!(deep.name, "deep");
        assert_eq!(deep.children.as_ref().unwrap()[0].name, "x.MD");

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_new_entry_is_named_where_it_can_go() {
        let root = std::env::temp_dir().join(format!("fasttext-new-entry-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("taken.md"), "").unwrap();
        let file = |name| new_entry_path(&root, name, NewEntry::File);
        let folder = |name| new_entry_path(&root, name, NewEntry::Folder);

        // A file is a Markdown file, whether or not its name says so.
        assert_eq!(file(" 笔记 "), Ok(root.join("笔记.md")));
        assert_eq!(file("readme.markdown"), Ok(root.join("readme.markdown")));
        assert_eq!(file("v1.2"), Ok(root.join("v1.2.md")));
        // A folder is called what it was called.
        assert_eq!(folder("草稿"), Ok(root.join("草稿")));
        // Nothing there already is taken, file or folder.
        assert!(file("taken").is_err() && file("taken.md").is_err());
        assert!(folder("sub").is_err() && folder("taken.md").is_err());
        // Nor what would end up elsewhere, hidden, or nowhere.
        for name in ["", "  ", "a/b", "a\\b", "a:b", ".hidden"] {
            assert!(file(name).is_err(), "{name:?}");
        }

        // What is offered is free.
        assert_eq!(free_name(&root, NewEntry::File), "未命名");
        std::fs::write(root.join("未命名.md"), "").unwrap();
        assert_eq!(free_name(&root, NewEntry::File), "未命名 2");
        assert_eq!(free_name(&root, NewEntry::Folder), "新建文件夹");

        // Made, and not over what is there.
        make_entry(&root.join("new.md"), NewEntry::File).unwrap();
        std::fs::write(root.join("new.md"), "kept").unwrap();
        assert!(make_entry(&root.join("new.md"), NewEntry::File).is_err());
        assert_eq!(
            std::fs::read_to_string(root.join("new.md")).unwrap(),
            "kept"
        );
        make_entry(&root.join("dir"), NewEntry::Folder).unwrap();
        assert!(root.join("dir").is_dir());

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_files_of_a_folder_are_listed_in_the_order_asked_for() {
        use std::time::{Duration, SystemTime};

        let root = std::env::temp_dir().join(format!("fasttext-order-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&root);
        for dir in ["zeta", "Alpha"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(root.join(dir).join("in.md"), "").unwrap();
        }
        // Written in this order, a day apart: by name they go b, a, c the
        // other way round from how old they are.
        let day = Duration::from_secs(24 * 60 * 60);
        for (age, file) in [(3, "b.md"), (2, "a.md"), (1, "C.md")] {
            let path = root.join(file);
            std::fs::write(&path, "").unwrap();
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(SystemTime::now() - day * age)
                .unwrap();
        }
        let listed = |by, reversed| {
            let Scan { nodes, .. } = scan_folder(&root, Order { by, reversed });
            nodes
                .iter()
                .map(|node| node.name.clone())
                .collect::<Vec<_>>()
        };

        // The folders are first whatever the order, and by name.
        assert_eq!(
            listed(FileSort::Name, false),
            ["Alpha", "zeta", "a.md", "b.md", "C.md"]
        );
        assert_eq!(
            listed(FileSort::Name, true),
            ["zeta", "Alpha", "C.md", "b.md", "a.md"]
        );
        // By when they were written, from the oldest or from the newest;
        // the folders keep to their names.
        assert_eq!(
            listed(FileSort::Modified, false),
            ["Alpha", "zeta", "b.md", "a.md", "C.md"]
        );
        assert_eq!(
            listed(FileSort::Modified, true),
            ["Alpha", "zeta", "C.md", "a.md", "b.md"]
        );
        // When each was made is the system's to say, and all of these were
        // made within the same moment: only that all are listed is certain.
        assert_eq!(listed(FileSort::Created, false).len(), 5);

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_scan_says_when_it_left_files_out() {
        let root = std::env::temp_dir().join(format!("fasttext-limits-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&root);
        for dir in ["one/two/three", "pictures/more"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        for file in [
            "a.md",
            "b.md",
            "one/c.md",
            "one/two/d.md",
            "one/two/three/e.md",
        ] {
            std::fs::write(root.join(file), "").unwrap();
        }
        std::fs::write(root.join("pictures/more/photo.png"), "").unwrap();
        let count = |scan: &Scan| {
            fn files(nodes: &[FileNode]) -> usize {
                nodes
                    .iter()
                    .map(|node| node.children.as_deref().map_or(1, files))
                    .sum()
            }
            files(&scan.nodes)
        };

        // Room for all of it.
        let all = scan_within(&root, 8, 100, Order::default());
        assert_eq!((count(&all), all.partial), (5, false));
        // Exactly as many files as may be listed is still all of them.
        let exact = scan_within(&root, 8, 5, Order::default());
        assert_eq!((count(&exact), exact.partial), (5, false));
        // One fewer, and one is left out.
        let short = scan_within(&root, 8, 4, Order::default());
        assert_eq!((count(&short), short.partial), (4, true));
        // Not far enough down for the deepest file.
        let shallow = scan_within(&root, 3, 100, Order::default());
        assert_eq!((count(&shallow), shallow.partial), (4, true));

        // A folder too far down that holds no Markdown leaves nothing out.
        std::fs::remove_dir_all(root.join("one")).unwrap();
        std::fs::remove_dir_all(root.join("pictures/more")).unwrap();
        std::fs::write(root.join("pictures/photo.png"), "").unwrap();
        let pictures = scan_within(&root, 1, 100, Order::default());
        assert_eq!((count(&pictures), pictures.partial), (2, false));

        std::fs::remove_dir_all(root).unwrap();
    }
}
