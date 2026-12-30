//! The sidebar: the documents that are open and the Markdown files of an
//! opened folder, the outline of the active document, and a search of the
//! folder.

mod files;
mod outline;
mod scan;

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Escape, Input, InputEvent, InputState},
    list::ListItem,
    tooltip::Tooltip,
    tree::{TreeItem, TreeState, tree},
    v_flex,
};
use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

pub use scan::Order;
use scan::*;
pub(super) use scan::{MAX_DEPTH, MAX_ENTRIES, markdown_files, new_entry_path};

use super::{
    SidebarTab, Workspace, chrome::STRIP_HEIGHT, rename::RenamePlace, search::FolderSearch,
};
use crate::{
    actions::{
        NewDocument, NewFile, NewFolder, OPEN_LIST_CONTEXT, OpenFile, OpenFolder, SearchFolder,
        ShowFiles, ShowListOfFiles, ShowOutline, ToggleSettings, WORKSPACE_CONTEXT, folder_menu,
    },
    settings::{FileSort, Settings},
};

pub(super) struct Sidebar {
    pub visible: bool,
    /// The list of open documents, which keeps the focus once a row of it
    /// is clicked, as the Finder's list does, so that Return renames.
    pub list_focus: FocusHandle,
    pub tab: SidebarTab,
    /// The folder whose files are listed: one of [`Self::folders`].
    pub folder: Option<PathBuf>,
    /// The folder by its canonical path, which is how open documents are
    /// known, to tell which of them are in it.
    canonical_folder: Option<PathBuf>,
    /// The folders that are open, in the order they were opened, each with
    /// its canonical path. One of them shows its files; the others are a
    /// row each above and below it, and a press on a row shows that one.
    pub folders: Vec<(PathBuf, Option<PathBuf>)>,
    pub search: FolderSearch,
    tree: Entity<TreeState>,
    /// What the files of the folder are listed by.
    pub order: Order,
    /// Whether the folder holds more than is listed; see [`Scan`].
    partial: bool,
    /// Whether the folder has been read since it was opened: until then an
    /// empty list says nothing about it.
    listed: bool,
    scan: Option<Task<()>>,
    /// The name of a new file or folder, while it is being asked for.
    pub naming: Option<Naming>,
    /// The headings of the outline that were last made into rows: those in
    /// view, however many the document has.
    outline_rows: std::rc::Rc<std::cell::Cell<std::ops::Range<usize>>>,
    /// The headings folded in the outline, of each document that has any.
    outline_folded: std::collections::HashMap<EntityId, HashSet<crate::markdown::HeadingMark>>,
}

/// What the button on a row of the list of files does. The tab's own
/// button closes the tab, and the file stays listed.
const REMOVE_FROM_LIST: &str = "从列表中移除";

/// A new file or a new folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewEntry {
    File,
    Folder,
}

/// The field at the head of the folder that asks what a new file or folder
/// is to be called.
pub(super) struct Naming {
    kind: NewEntry,
    /// The folder it goes into.
    within: PathBuf,
    input: Entity<InputState>,
    /// The name the field came with. A field left with it, or empty, was
    /// not answered.
    offered: String,
    /// Why the name typed cannot be taken, once Return was pressed on it.
    problem: Option<SharedString>,
    _subscription: Subscription,
}

impl Sidebar {
    pub fn new(settings: &Settings, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        Self {
            visible: settings.sidebar_visible,
            list_focus: cx.focus_handle(),
            tab: settings.sidebar_tab,
            order: Order {
                by: settings.file_sort,
                reversed: settings.file_sort_reversed,
            },
            folder: None,
            canonical_folder: None,
            folders: Vec::new(),
            search: FolderSearch::new(window, cx),
            tree: cx.new(|cx| TreeState::new(cx)),
            partial: false,
            listed: false,
            scan: None,
            naming: None,
            outline_rows: Default::default(),
            outline_folded: Default::default(),
        }
    }

    /// Shows the files of `folder`, which is open from now on if it was
    /// not: the folders open before it stay open.
    pub fn set_folder(&mut self, folder: PathBuf, cx: &mut Context<Workspace>) {
        self.canonical_folder = crate::paths::canonical(&folder).ok();
        if self.place_of(&folder).is_none() {
            self.folders
                .push((folder.clone(), self.canonical_folder.clone()));
        }
        self.folder = Some(folder);
        self.listed = false;
        self.naming = None;
        self.tree
            .update(cx, |tree, cx| tree.set_items(Vec::<TreeItem>::new(), cx));
        self.refresh(cx);
    }

    /// Has `folder` open without listing its files: a row of the sidebar,
    /// read when it is asked for. As the folders that were open come back
    /// when the app starts, in the order they had.
    pub fn keep_folder(&mut self, folder: PathBuf) {
        if self.place_of(&folder).is_none() {
            let canonical = crate::paths::canonical(&folder).ok();
            self.folders.push((folder, canonical));
        }
    }

    /// Where `folder` is among the open ones.
    fn place_of(&self, folder: &Path) -> Option<usize> {
        let canonical = crate::paths::canonical(folder).ok();
        self.folders.iter().position(|(open, open_canonical)| {
            open == folder || (canonical.is_some() && *open_canonical == canonical)
        })
    }

    /// The open folder a document at `path`, its canonical path, is in:
    /// the innermost, where one open folder is inside another.
    pub fn folder_holding(&self, path: &Path) -> Option<&Path> {
        self.folders
            .iter()
            .filter(|(_, canonical)| {
                canonical
                    .as_deref()
                    .is_some_and(|canonical| path.starts_with(canonical))
            })
            .max_by_key(|(_, canonical)| canonical.as_ref().map(|path| path.as_os_str().len()))
            .map(|(folder, _)| folder.as_path())
    }

    /// Closes `folder`, one of the open ones. If it was the one listing
    /// its files, another does in its place: the one after it, or before
    /// it at the end; with none left the sidebar shows no folder. The
    /// files in it are untouched, and so are the documents open from it.
    pub fn close_folder(&mut self, folder: &Path, cx: &mut Context<Workspace>) {
        let Some(place) = self.place_of(folder) else {
            return;
        };
        let (closed, _) = self.folders.remove(place);
        if self.folder.as_ref() != Some(&closed) {
            return;
        }
        self.folder = None;
        self.canonical_folder = None;
        self.scan = None;
        self.partial = false;
        self.listed = false;
        self.naming = None;
        self.tree
            .update(cx, |tree, cx| tree.set_items(Vec::<TreeItem>::new(), cx));
        if let Some(last) = self.folders.len().checked_sub(1) {
            let next = self.folders[place.min(last)].0.clone();
            self.set_folder(next, cx);
        }
    }

    /// Whether a document at `path` is one of the folder's. One never
    /// saved, with no path, is not.
    pub fn holds(&self, path: Option<&Path>) -> bool {
        path.is_some_and(|path| self.listed_path(path).is_some())
    }

    /// The path the list of the folder gives `path`, an open document's
    /// canonical path, if it is in the folder.
    pub fn listed_path(&self, path: &Path) -> Option<PathBuf> {
        let inner = path.strip_prefix(self.canonical_folder.as_ref()?).ok()?;
        Some(self.folder.as_ref()?.join(inner))
    }

    /// Lists the folder again, off the main thread.
    pub fn refresh(&mut self, cx: &mut Context<Workspace>) {
        self.refresh_showing(None, cx);
    }

    /// Lists the folder again, off the main thread. The folders that were
    /// open in the list stay open, and `shown`, a file or folder just made,
    /// is brought into sight: the folders it is in are opened, and so is it,
    /// if it is a folder.
    pub fn refresh_showing(&mut self, shown: Option<PathBuf>, cx: &mut Context<Workspace>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let order = self.order;
        let scan = cx.background_spawn(async move { scan_folder(&folder, order) });
        let tree = self.tree.clone();
        self.scan = Some(cx.spawn(async move |this, cx| {
            let Scan { nodes, partial } = scan.await;
            tree.update(cx, |tree, cx| {
                let mut open: HashSet<String> = (0..)
                    .map_while(|ix| tree.entry(ix))
                    .filter(|entry| entry.is_folder() && entry.is_expanded())
                    .map(|entry| entry.item().id.to_string())
                    .collect();
                let shown =
                    shown.map(|path| SharedString::from(path.to_string_lossy().into_owned()));
                // A folder just made is shown open, with nothing in it.
                open.extend(shown.as_ref().map(|id| id.to_string()));
                let items: Vec<_> = nodes
                    .into_iter()
                    .map(|node| tree_item(node, &open))
                    .collect();
                tree.set_items(items, cx);
                if let Some(id) = shown {
                    tree.reveal_item(&id, ScrollStrategy::Nearest, cx);
                }
            });
            _ = this.update(cx, |this, cx| {
                this.sidebar.partial = partial;
                this.sidebar.listed = true;
                cx.notify();
            });
        }));
    }

    /// Whether the folder was read and has nothing in it to list.
    fn is_empty(&self, cx: &App) -> bool {
        self.listed && self.tree.read(cx).entry(0).is_none()
    }
}

impl Workspace {
    pub(super) fn render_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab = self.sidebar.tab;
        // The tabs are told apart by their pictures; what each is called is
        // in its tooltip, and at the head of what it shows.
        //
        // They lie on the sidebar itself, with no well under them: the one
        // showing is told by a wash of the sidebar's own ink, the others
        // are quieter still, so nothing here is a color of its own.
        let (ink, quiet) = (cx.theme().sidebar_foreground, cx.theme().muted_foreground);
        // Drawn here rather than as the kit's buttons, whose pictures come
        // in the sizes of their text: these stand alone, and are larger.
        // The pictures are the app's own, see `RAIL_FILES`.
        let rail_button = |id: &'static str,
                           picture: &'static [u8],
                           hint: &'static str,
                           chosen: bool,
                           key: Option<Box<dyn Action>>| {
            div()
                .id(id)
                .test_support()
                .size(RAIL_BUTTON)
                .flex()
                .items_center()
                .justify_center()
                .rounded(RAIL_BUTTON_RADIUS)
                .cursor_pointer()
                .map(|button| {
                    if chosen {
                        button.bg(ink.opacity(0.09)).text_color(ink)
                    } else {
                        button
                            .text_color(quiet)
                            .hover(move |style| style.bg(ink.opacity(0.05)).text_color(ink))
                    }
                })
                .child(Icon::default().data(picture).size(RAIL_ICON))
                // With the key that shows it, whichever that is now.
                .tooltip(move |window, cx| {
                    let tooltip = Tooltip::new(hint);
                    match &key {
                        Some(key) => tooltip.action(key.as_ref(), Some(WORKSPACE_CONTEXT)),
                        None => tooltip,
                    }
                    .build(window, cx)
                })
        };
        let tab_button = |id: &'static str,
                          picture: &'static [u8],
                          hint: &'static str,
                          this_tab: SidebarTab,
                          key: Option<Box<dyn Action>>| {
            rail_button(id, picture, hint, tab == this_tab, key)
        };
        let show = |this_tab: SidebarTab| {
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.sidebar.tab = this_tab;
                this.save_settings();
                cx.notify();
            })
        };

        h_flex()
            .id("sidebar")
            .test_support()
            .size_full()
            .items_start()
            .bg(self.chrome_surface(cx.theme().sidebar, cx))
            .text_color(cx.theme().sidebar_foreground)
            .child(
                // The tabs, one under the other at the window's edge, which
                // leaves the whole width beside them to what they show.
                v_flex()
                    .id("sidebar-rail")
                    .test_support()
                    .flex_shrink_0()
                    .w(RAIL_WIDTH)
                    .h_full()
                    // A shade deeper than the sidebar, so that the tabs
                    // read as a strip of their own beside what they show,
                    // without a line between them. Laid over the sidebar's
                    // own color, so it holds over a wallpaper too.
                    .bg(gpui_kit::black().opacity(if cx.theme().is_dark() {
                        RAIL_SHADE_DARK
                    } else {
                        RAIL_SHADE_LIGHT
                    }))
                    .items_center()
                    .pt(RAIL_TOP)
                    .child(
                        v_flex()
                            .gap(RAIL_GAP)
                            .child(
                                tab_button(
                                    "sidebar-open-documents",
                                    RAIL_OPEN,
                                    "文件：单独打开的，关了标签页也留在这里",
                                    SidebarTab::OpenDocuments,
                                    Some(Box::new(ShowListOfFiles)),
                                )
                                .on_click(show(SidebarTab::OpenDocuments)),
                            )
                            .child(
                                tab_button(
                                    "sidebar-files",
                                    RAIL_FILES,
                                    "文件夹",
                                    SidebarTab::Files,
                                    Some(Box::new(ShowFiles)),
                                )
                                .on_click(show(SidebarTab::Files)),
                            )
                            .child(
                                tab_button(
                                    "sidebar-outline",
                                    RAIL_OUTLINE,
                                    "大纲",
                                    SidebarTab::Outline,
                                    Some(Box::new(ShowOutline)),
                                )
                                .on_click(show(SidebarTab::Outline)),
                            )
                            .child(
                                tab_button(
                                    "sidebar-search",
                                    RAIL_SEARCH,
                                    "搜索文件夹里的笔记和打开的文档",
                                    SidebarTab::Search,
                                    Some(Box::new(SearchFolder)),
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.show_folder_search(window, cx);
                                    },
                                )),
                            ),
                    )
                    // The settings are not a tab of the sidebar: they stand
                    // at the foot of the strip, away from the tabs, where
                    // the corner of the window is theirs.
                    .child(div().flex_1())
                    .child(
                        rail_button(
                            "settings-button",
                            RAIL_SETTINGS,
                            "设置：外观、壁纸、启动动画、AI",
                            self.settings_open,
                            Some(Box::new(ToggleSettings)),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_settings(window, cx);
                        })),
                    )
                    .pb(RAIL_FOOT),
            )
            .child(
                div()
                    .id("sidebar-content")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .map(|this| match tab {
                        SidebarTab::Files => this.child(self.render_files(window, cx)),
                        SidebarTab::OpenDocuments => {
                            this.child(v_flex().size_full().child(self.render_single_files(cx)))
                        }
                        SidebarTab::Outline => this.child(self.render_outline(window, cx)),
                        SidebarTab::Search => this.child(self.render_search(window, cx)),
                    }),
            )
    }

    /// The way to a folder, all the folder's tab shows while there is none;
    /// see [`empty_state`].
    fn render_folder_hint(&self, cx: &mut Context<Self>) -> AnyElement {
        empty_state(
            "folder-hint",
            Icon::default().data(RAIL_FILES),
            "还没有打开文件夹",
            None,
            Some(open_folder_button().into_any_element()),
            cx,
        )
        .size_full()
        .test_support()
        .into_any_element()
    }

    /// What an empty folder shows: that it is, and the way to a first note.
    fn render_empty_folder(&self, cx: &mut Context<Self>) -> AnyElement {
        let button = Button::new("new-file-in-empty-folder")
            .outline()
            .small()
            .label("新建文件")
            .on_click(cx.listener(|this, _, window, cx| {
                this.start_naming(NewEntry::File, None, window, cx);
            }));
        empty_state(
            "empty-folder",
            Icon::default().data(NEW_FILE),
            "还没有笔记",
            None,
            Some(button.into_any_element()),
            cx,
        )
        .size_full()
        .test_support()
        .into_any_element()
    }

    /// The field that asks for the name of a new file or folder, under the
    /// head of the folder `root`, while one is being made.
    fn render_naming(&self, root: &Path, cx: &mut Context<Self>) -> Option<AnyElement> {
        let naming = self.sidebar.naming.as_ref()?;
        let muted = cx.theme().muted_foreground;
        let icon = match naming.kind {
            NewEntry::File => IconName::FileText,
            NewEntry::Folder => IconName::Folder,
        };
        // Said only where it is not the top of the folder, which is where
        // the field is.
        let place = naming
            .within
            .strip_prefix(root)
            .ok()
            .filter(|inner| !inner.as_os_str().is_empty())
            .map(|inner| format!("放在 {} 里", inner.to_string_lossy()));
        Some(
            v_flex()
                .id("naming")
                .test_support()
                .flex_shrink_0()
                .gap_1()
                .px_2()
                .pb_1p5()
                .child(
                    h_flex()
                        .gap_1p5()
                        .pl_1()
                        .child(Icon::new(icon).small().text_color(muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .on_action(cx.listener(|this, _: &Escape, window, cx| {
                                    this.cancel_naming(window, cx);
                                }))
                                .child(Input::new(&naming.input).small()),
                        ),
                )
                .map(|this| match (&naming.problem, place) {
                    (Some(problem), _) => this.child(
                        div()
                            .pl(px(26.))
                            .text_xs()
                            .text_color(cx.theme().danger)
                            .child(problem.clone()),
                    ),
                    (None, Some(place)) => this.child(
                        div()
                            .pl(px(26.))
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(place),
                    ),
                    (None, None) => this,
                })
                .into_any_element(),
        )
    }

    /// Asks, at the head of the folder, what a new file or folder in
    /// `within` is to be called. With `None` it goes where the document
    /// showing is, if that is in the folder, or else at the top of it.
    ///
    /// With no folder in the sidebar there is nowhere for it to go: a new
    /// file is then a new document, as `⌘N` makes, and a new folder is
    /// nothing.
    pub(super) fn start_naming(
        &mut self,
        kind: NewEntry,
        within: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.sidebar.folder.clone() else {
            if kind == NewEntry::File {
                self.on_new_document(&NewDocument, window, cx);
            }
            return;
        };
        let within = within
            .filter(|within| within.starts_with(&root))
            .or_else(|| self.folder_of_active_document(&root, cx))
            .unwrap_or(root);
        let offered = free_name(&within, kind);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(offered.clone()));
        input.update(cx, |input, cx| {
            input.select_all(window, cx);
            input.focus(window, cx);
        });
        let _subscription = cx.subscribe_in(&input, window, Self::on_naming_input);
        self.sidebar.naming = Some(Naming {
            kind,
            within,
            input,
            offered,
            problem: None,
            _subscription,
        });
        if !(self.sidebar.visible && self.sidebar.tab == SidebarTab::Files) {
            self.sidebar.visible = true;
            self.sidebar.tab = SidebarTab::Files;
            self.save_settings();
        }
        cx.notify();
    }

    /// The folder the document showing is in, as the list of `root` names
    /// it, if it is in there.
    fn folder_of_active_document(&self, root: &Path, cx: &App) -> Option<PathBuf> {
        // Open documents are known by their canonical paths, the list by
        // the path the folder was opened with.
        let path = self.active_document().read(cx).path()?;
        let canonical_root = crate::paths::canonical(root).ok()?;
        let inner = path.parent()?.strip_prefix(&canonical_root).ok()?;
        Some(root.join(inner)).filter(|folder| folder.is_dir())
    }

    fn on_naming_input(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::PressEnter { .. } => self.finish_naming(true, window, cx),
            // Clicking away keeps a name that was typed, as the system's
            // file manager does, but opens nothing over what was clicked.
            InputEvent::Blur => self.finish_naming(false, window, cx),
            InputEvent::Change => {
                if let Some(naming) = &mut self.sidebar.naming
                    && naming.problem.take().is_some()
                {
                    cx.notify();
                }
            }
            InputEvent::Focus => {}
        }
    }

    /// Makes the file or folder the field names. `answered` is whether
    /// Return was pressed: then a name that cannot be taken is said why,
    /// and a new file is opened. Otherwise the field was left, and a name
    /// not typed, or not usable, makes nothing.
    fn finish_naming(&mut self, answered: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(naming) = &mut self.sidebar.naming else {
            return;
        };
        let name = naming.input.read(cx).value().trim().to_string();
        // Left without a name: nothing is made, and the focus stays where
        // it went.
        let unanswered = |this: &mut Self, cx: &mut Context<Self>| {
            this.sidebar.naming = None;
            cx.notify();
        };
        if !answered && (name.is_empty() || name == naming.offered) {
            return unanswered(self, cx);
        }
        let path = match new_entry_path(&naming.within, &name, naming.kind) {
            Ok(path) => path,
            Err(problem) if answered => {
                naming.problem = Some(problem.into());
                return cx.notify();
            }
            Err(_) => return unanswered(self, cx),
        };
        let naming = self.sidebar.naming.take().expect("asked for above");
        let kind = naming.kind;
        let made = cx.background_spawn({
            let path = path.clone();
            async move { make_entry(&path, kind) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let made = made.await;
            this.update_in(cx, |this, window, cx| {
                match made {
                    Ok(()) => {
                        this.sidebar.refresh_showing(Some(path.clone()), cx);
                        match kind {
                            NewEntry::File if answered => {
                                this.open_file_of_folder(path, window, cx)
                            }
                            _ if answered => this.focus_active_pane(window, cx),
                            _ => {}
                        }
                    }
                    // Asked again, with why, if it was asked for; the
                    // field is still there to change the name in.
                    Err(error) if answered => {
                        naming.input.update(cx, |input, cx| input.focus(window, cx));
                        this.sidebar.naming = Some(Naming {
                            problem: Some(format!("没能建立：{error}").into()),
                            ..naming
                        });
                    }
                    Err(_) => {}
                }
                cx.notify();
            })
        })
        .detach_and_log_err(cx);
    }

    /// Puts away the field for a new name, making nothing.
    fn cancel_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.naming.take().is_some() {
            self.focus_active_pane(window, cx);
            cx.notify();
        }
    }

    /// Brings up, at `position`, what can be done in the folder `within`
    /// of the sidebar: a new file or folder in it, and `shown` in the
    /// system's file manager.
    fn show_folder_menu(
        &mut self,
        within: &Path,
        shown: &Path,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        folder_menu(within, shown).show(position, window, cx);
    }

    /// The folder's tab: the folder, or with none the way to one. The
    /// files opened one by one have the tab above it.
    fn render_files(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let files = v_flex().size_full();
        match self.sidebar.folder.clone() {
            // The folder that lists its files, among the others that are
            // open: those opened before it above it, the rest under it.
            Some(folder) => {
                let others: Vec<PathBuf> = self
                    .sidebar
                    .folders
                    .iter()
                    .map(|(open, _)| open.clone())
                    .collect();
                let place = others
                    .iter()
                    .position(|open| *open == folder)
                    .unwrap_or(others.len());
                let row = |(ix, other): (usize, &PathBuf)| self.render_other_folder(ix, other, cx);
                let above: Vec<_> = others.iter().enumerate().take(place).map(row).collect();
                let below: Vec<_> = others.iter().enumerate().skip(place + 1).map(row).collect();
                files
                    .children(above)
                    .child(self.render_folder(folder, cx))
                    .children(below)
            }
            None => files.child(self.render_folder_hint(cx)),
        }
        .into_any_element()
    }

    /// An open folder that is not listing its files: its name, in a row.
    /// A press lists them, in place of the one that did; the button the
    /// pointer brings out closes the folder.
    fn render_other_folder(&self, ix: usize, folder: &Path, cx: &Context<Self>) -> AnyElement {
        let name = folder_name(folder);
        let muted = cx.theme().muted_foreground;
        let (shown, closed) = (folder.to_path_buf(), folder.to_path_buf());
        pane_head()
            .id(("other-folder", ix))
            .test_support()
            .group("other-folder")
            .pr_1p5()
            .gap_1()
            .cursor_pointer()
            .hover(|style| style.bg(cx.theme().sidebar_accent.opacity(0.6)))
            .child(
                Icon::new(IconName::ChevronRight)
                    .xsmall()
                    .text_color(muted.opacity(0.7)),
            )
            .child(pane_title(name, cx).flex_1())
            .child(
                crate::ui::row_close(("close-other-folder", ix), "other-folder", cx)
                    .test_support()
                    .flex_shrink_0()
                    .tooltip(|window, cx| {
                        Tooltip::new("关闭这个文件夹和从它里面打开的文档").build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_folder_at(&closed, window, cx);
                    })),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_paths(vec![shown.clone()], window, cx);
            }))
            .into_any_element()
    }

    fn render_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) -> AnyElement {
        // Known as the list names them, which may not be how the open
        // documents are (by their canonical paths).
        let active_path = self
            .active_document()
            .read(cx)
            .path()
            .and_then(|path| self.sidebar.listed_path(path))
            .map(|path| path.to_string_lossy().into_owned());
        // What of the folder is open with changes not saved: it is shown
        // here, not in the open documents above, so the dot is too.
        let unsaved: HashSet<String> = self
            .documents
            .iter()
            .filter_map(|open| {
                let document = open.document.read(cx);
                let path = document.path().filter(|_| document.is_dirty())?;
                let listed = self.sidebar.listed_path(path)?;
                Some(listed.to_string_lossy().into_owned())
            })
            .collect();
        let workspace = cx.entity();

        v_flex()
            .id("folder")
            .test_support()
            .flex_1()
            .min_h_0()
            .child(self.render_folder_head(&folder, cx))
            .when_some(self.render_naming(&folder, cx), |this, naming| {
                this.child(naming)
            })
            .child(
                div()
                    .id("folder-tree")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    // A right click below the files is about the folder
                    // itself; one on a file or folder stops before here.
                    .on_mouse_down(MouseButton::Right, {
                        let folder = folder.clone();
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.show_folder_menu(&folder, &folder, event.position, window, cx);
                        })
                    })
                    .map(|this| {
                        if self.sidebar.is_empty(cx) && self.sidebar.naming.is_none() {
                            this.child(self.render_empty_folder(cx))
                        } else {
                            this.child(
                                tree(&self.sidebar.tree, move |ix, entry, _, _, cx| {
                                    let item = entry.item();
                                    // The line in a folder with nothing in it.
                                    if entry.is_disabled() {
                                        return ListItem::new(ix)
                                            .disabled(true)
                                            .w_full()
                                            .py_1()
                                            .pl(px(14.) * entry.depth() + px(8.) + px(22.))
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(item.label.clone());
                                    }
                                    let is_folder = entry.is_folder();
                                    let icon = if !is_folder {
                                        IconName::FileText
                                    } else if entry.is_expanded() {
                                        IconName::FolderOpen
                                    } else {
                                        IconName::Folder
                                    };
                                    let is_active =
                                        active_path.as_deref() == Some(item.id.as_ref());
                                    let is_unsaved =
                                        !is_folder && unsaved.contains(item.id.as_ref());
                                    let path = PathBuf::from(item.id.as_ref());
                                    let workspace = workspace.clone();

                                    ListItem::new(ix)
                                        .w_full()
                                        .rounded(cx.theme().radius)
                                        .py_1()
                                        .pr_2()
                                        .pl(px(14.) * entry.depth() + px(8.))
                                        // The tree sets `selected` from its own keyboard
                                        // selection, so the open file is marked by color.
                                        .when(is_active, |this| {
                                            this.bg(cx.theme().sidebar_accent)
                                                .text_color(cx.theme().sidebar_accent_foreground)
                                        })
                                        .child(
                                            h_flex()
                                                .gap_1p5()
                                                .min_w_0()
                                                .text_sm()
                                                .child(
                                                    Icon::new(icon)
                                                        .small()
                                                        .text_color(cx.theme().muted_foreground),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .truncate()
                                                        .child(item.label.clone()),
                                                )
                                                .when(is_unsaved, |this| {
                                                    this.child(
                                                        div()
                                                            .id(("unsaved-in-folder", ix))
                                                            .test_support()
                                                            .flex_shrink_0()
                                                            .size_5()
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .child(
                                                                div().size_1p5().rounded_full().bg(
                                                                    cx.theme().muted_foreground,
                                                                ),
                                                            ),
                                                    )
                                                }),
                                        )
                                        // Out of the window, into another
                                        // application, as from the file manager.
                                        .map(|this| {
                                            crate::ui::drags_out(
                                                this,
                                                path.clone(),
                                                is_folder,
                                                item.label.clone(),
                                            )
                                        })
                                        .on_click({
                                            let (workspace, path) =
                                                (workspace.clone(), path.clone());
                                            move |_, window, cx| {
                                                if !is_folder {
                                                    workspace.update(cx, |this, cx| {
                                                        this.open_file_of_folder(
                                                            path.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                }
                                            }
                                        })
                                        // New files go into the folder clicked, or
                                        // beside the file.
                                        .on_mouse_down(
                                            MouseButton::Right,
                                            move |event, window, cx| {
                                                cx.stop_propagation();
                                                let within = if is_folder {
                                                    path.clone()
                                                } else {
                                                    path.parent().map_or_else(
                                                        || path.clone(),
                                                        Path::to_path_buf,
                                                    )
                                                };
                                                workspace.update(cx, |this, cx| {
                                                    this.show_folder_menu(
                                                        &within,
                                                        &path,
                                                        event.position,
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            },
                                        )
                                })
                                .text_sm()
                                .px_1()
                                .size_full(),
                            )
                        }
                    }),
            )
            // Said, not left to be found out by a file that is missing.
            .when(self.sidebar.partial, |this| {
                this.child(
                    div()
                        .id("folder-partial")
                        .test_support()
                        .flex_shrink_0()
                        .px_3()
                        .py_1p5()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(super::search::partial_note()),
                )
            })
            .into_any_element()
    }

    /// The head of the folder that lists its files: what it is called,
    /// and what can be done in it and to it.
    fn render_folder_head(&self, folder: &Path, cx: &mut Context<Self>) -> Div {
        let folder_name = folder_name(folder);
        pane_head()
            .justify_between()
            .pr_1p5()
            .child(pane_title(folder_name, cx))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_0p5()
                    .child(
                        Button::new("new-file")
                            .ghost()
                            .xsmall()
                            .icon(Icon::default().data(NEW_FILE))
                            .tooltip_with_action(
                                "新建文件",
                                &NewFile::HERE,
                                Some(WORKSPACE_CONTEXT),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_naming(NewEntry::File, None, window, cx);
                            })),
                    )
                    .child(
                        Button::new("new-folder")
                            .ghost()
                            .xsmall()
                            .icon(Icon::default().data(NEW_FOLDER))
                            .tooltip_with_action(
                                "新建文件夹",
                                &NewFolder::HERE,
                                Some(WORKSPACE_CONTEXT),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_naming(NewEntry::Folder, None, window, cx);
                            })),
                    )
                    // One more beside this one: they are all
                    // open, each a row here.
                    .child(
                        Button::new("open-another-folder")
                            .ghost()
                            .xsmall()
                            .icon(IconName::FolderOpen)
                            .tooltip_with_action(
                                "再打开一个文件夹…",
                                &OpenFolder,
                                Some(WORKSPACE_CONTEXT),
                            )
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(OpenFolder), cx);
                            }),
                    )
                    .child(
                        Button::new("refresh-folder")
                            .ghost()
                            .xsmall()
                            .icon(IconName::RefreshCw)
                            .tooltip("重新读取文件夹")
                            .on_click(cx.listener(|this, _, _, cx| this.sidebar.refresh(cx))),
                    )
                    // The folder goes from the sidebar; nothing on
                    // disk does, and open documents stay open.
                    .child(
                        Button::new("close-folder")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip("关闭文件夹和从它里面打开的文档（文件不会被删除）")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_folder(window, cx)),
                            ),
                    ),
            )
    }
}

/// How wide the strip of the sidebar's tabs is, and how far below the top of
/// the sidebar they begin: the first level with the row of tabs beside it.
const RAIL_WIDTH: Pixels = px(50.);
const RAIL_TOP: Pixels = px(1.);
/// How far above the foot of the sidebar the settings stand: as far as
/// the tabs stand from its sides.
const RAIL_FOOT: Pixels = px(8.);
/// How large a tab of the sidebar is, how round, and how large the picture
/// in it.
const RAIL_BUTTON: Pixels = px(34.);
const RAIL_BUTTON_RADIUS: Pixels = px(10.);
const RAIL_ICON: Pixels = px(20.);
/// How much deeper the strip of tabs is than the rest of the sidebar, as
/// the share of black laid over it. Dark needs more for the same step.
const RAIL_SHADE_LIGHT: f32 = 0.04;
const RAIL_SHADE_DARK: f32 = 0.3;

/// The space between two tabs.
const RAIL_GAP: Pixels = px(6.);

/// The pictures of the tabs, drawn for this place. The kit's are drawn for
/// the size of a line of text: at this size their lines come out heavier
/// than those of the title bar's, and their corners hard. These have lines
/// as heavy as the title bar's pictures have at theirs, and rounder shapes.
const RAIL_FILES: &[u8] = include_bytes!("../../assets/icons/sidebar-files.svg");
const RAIL_OUTLINE: &[u8] = include_bytes!("../../assets/icons/sidebar-outline.svg");
pub(super) const RAIL_SEARCH: &[u8] = include_bytes!("../../assets/icons/sidebar-search.svg");
const RAIL_SETTINGS: &[u8] = include_bytes!("../../assets/icons/sidebar-settings.svg");
/// The same glass with nothing in it, for a search that found nothing.
pub(super) const SEARCH_NONE: &[u8] = include_bytes!("../../assets/icons/sidebar-search-none.svg");
const RAIL_OPEN: &[u8] = include_bytes!("../../assets/icons/sidebar-open.svg");

/// A new file and a new folder, at the head of the folder: Lucide's, which
/// the kit leaves out of the pictures it comes with.
const NEW_FILE: &[u8] = include_bytes!("../../assets/icons/new-file.svg");
const NEW_FOLDER: &[u8] = include_bytes!("../../assets/icons/new-folder.svg");

/// What a pane of the sidebar shows with nothing to list: a picture, a
/// word on why, and the one thing to do about it, one under the other.
/// `about` is a line or two more where the word is not all there is to
/// say, set further back and kept narrow, so that it reads as a caption.
///
/// They stand in the middle across, and a third of the way down rather than
/// halfway: in a tall pane a lone button halfway down reads as dropped
/// there, and the eye looks for it nearer the top. The picture and the word
/// make it read as the pane's own state rather than a stray control.
pub(super) fn empty_state(
    id: &'static str,
    picture: Icon,
    why: impl Into<SharedString>,
    about: Option<SharedString>,
    action: Option<AnyElement>,
    cx: &App,
) -> Stateful<Div> {
    let muted = cx.theme().muted_foreground;
    v_flex()
        .id(id)
        .items_center()
        .px_4()
        // Room above and twice as much below.
        .child(div().flex_1())
        .child(
            v_flex()
                .flex_shrink_0()
                .max_w_full()
                .items_center()
                .child(picture.size(px(28.)).text_color(muted.opacity(0.6)))
                .child(
                    div()
                        .mt_2()
                        .text_sm()
                        .text_color(muted)
                        // More than a line of it is set about the middle,
                        // as the lines under it are.
                        .when(about.is_some(), |this| this.max_w_full().text_center())
                        .child(why.into()),
                )
                .when_some(about, |this, about| {
                    this.child(
                        div()
                            .mt_1p5()
                            .max_w(ABOUT_WIDTH)
                            .text_xs()
                            .text_center()
                            .line_height(relative(1.55))
                            .text_color(muted.opacity(0.72))
                            .child(about),
                    )
                })
                .when_some(action, |this, action| {
                    this.child(div().mt_4().child(action))
                }),
        )
        .child(div().flex_1())
        .child(div().flex_1())
}

/// How wide the caption of an empty pane is let run: two or three short
/// lines in the middle of the pane, not one from edge to edge.
const ABOUT_WIDTH: Pixels = px(184.);

/// The button that asks for files to open.
fn open_file_button() -> Button {
    Button::new("open-file")
        .outline()
        .small()
        .label("打开文件…")
        .tooltip_with_action("打开 Markdown 文件", &OpenFile, None)
        .on_click(|_, window, cx| {
            window.dispatch_action(Box::new(OpenFile), cx);
        })
}

/// The button that asks for a folder to open.
pub(super) fn open_folder_button() -> Button {
    Button::new("open-folder")
        .outline()
        .small()
        .label("打开文件夹…")
        .tooltip("列出文件夹里所有的笔记")
        .on_click(|_, window, cx| {
            window.dispatch_action(Box::new(OpenFolder), cx);
        })
}

/// What a folder is called in the sidebar: the last part of its path, or
/// all of it where there is no such part.
pub(super) fn folder_name(folder: &Path) -> String {
    folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| folder.to_string_lossy().into_owned())
}

/// The row at the head of what a tab of the sidebar shows, as tall as the
/// tab strip beside the sidebar.
pub(super) fn pane_head() -> Div {
    h_flex().flex_shrink_0().h(STRIP_HEIGHT).pl_2()
}

/// What a tab of the sidebar shows is called, in that row.
pub(super) fn pane_title(title: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .min_w_0()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .truncate()
        .child(title.into())
}
