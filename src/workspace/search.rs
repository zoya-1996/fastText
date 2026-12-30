//! Searching the notes at hand for the lines that hold a piece of text:
//! every Markdown file below the sidebar's folder, and the documents that
//! are open, which with no folder are all there is to search.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    time::Duration,
};

use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, h_flex,
    input::{Input, InputEvent, InputState},
    kbd::Kbd,
    v_flex,
};
use gpui_kit::{assets::IconName, *};

use super::{
    SidebarTab, Workspace,
    sidebar::{
        MAX_DEPTH, MAX_ENTRIES, RAIL_SEARCH, SEARCH_NONE, empty_state, markdown_files,
        open_folder_button, pane_head,
    },
};
use crate::{
    actions::{SearchFolder, WORKSPACE_CONTEXT},
    document::read_markdown_file,
    markdown::{self, LineMatch},
};

/// How long typing must pause before the folder is searched.
const DEBOUNCE: Duration = Duration::from_millis(120);

/// The most matching lines a search keeps, in all and of one file.
const MAX_MATCHES: usize = 500;
const MAX_MATCHES_PER_FILE: usize = 100;

const ROW_HEIGHT: Pixels = px(26.);

/// The lines of one file that hold what was searched for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatches {
    /// The file, or nothing for a document never saved.
    pub path: PathBuf,
    /// The path below the folder, as shown; for an open document from
    /// elsewhere, what it is called.
    pub name: String,
    /// The open document these are the lines of, if it was open when they
    /// were found: by the ID of its entity.
    pub open: Option<u64>,
    pub lines: Vec<LineMatch>,
}

/// An open document as a search reads it: as it is now, saved or not.
struct OpenText {
    id: u64,
    /// Open documents are known by their canonical paths.
    path: Option<PathBuf>,
    title: String,
    text: String,
}

/// What a search of the folder found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchResults {
    /// What was searched for.
    pub query: String,
    pub files: Vec<FileMatches>,
    /// Whether there are more matching lines than were kept.
    pub truncated: bool,
    /// Whether part of the folder was not searched: it holds more files, or
    /// goes further down, than the app reads.
    pub partial: bool,
}

impl SearchResults {
    pub fn match_count(&self) -> usize {
        self.files.iter().map(|file| file.lines.len()).sum()
    }
}

/// A row of the list of results: a file, or one of its lines.
#[derive(Clone, Copy)]
enum Row {
    File(usize),
    Line(usize, usize),
}

/// The search tab of the sidebar.
pub(super) struct FolderSearch {
    pub input: Entity<InputState>,
    results: SearchResults,
    rows: Vec<Row>,
    /// Whether a search is under way, its results not yet in.
    searching: bool,
    task: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    _subscription: Subscription,
}

impl FolderSearch {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索笔记"));
        let _subscription = cx.subscribe_in(&input, window, Workspace::on_search_input);
        Self {
            input,
            results: SearchResults::default(),
            rows: Vec::new(),
            searching: false,
            task: None,
            scroll: UniformListScrollHandle::new(),
            _subscription,
        }
    }
}

/// Searches the Markdown files below `root`, if there is a folder, and then
/// the documents that are `open` from elsewhere or were never saved. A file
/// of the folder that is open is searched as the document has it, which may
/// be ahead of what is on disk.
fn search_notes(roots: &[PathBuf], query: &str, open: &[OpenText]) -> SearchResults {
    let mut results = SearchResults {
        query: query.to_string(),
        ..SearchResults::default()
    };
    let mut left = MAX_MATCHES;
    // The lines of one text, as many as there is room for.
    let mut find = |text: &str, results: &mut SearchResults| -> Vec<LineMatch> {
        let limit = left.min(MAX_MATCHES_PER_FILE);
        // One more than is kept tells whether any were left out.
        let mut lines = markdown::find_lines(text, query, limit + 1);
        if lines.len() > limit {
            lines.truncate(limit);
            results.truncated = true;
        }
        left -= lines.len();
        lines
    };
    let by_path: HashMap<&Path, &OpenText> = open
        .iter()
        .filter_map(|document| Some((document.path.as_deref()?, document)))
        .collect();
    let mut searched: HashSet<u64> = HashSet::new();

    // A file in two of the folders, one of which is inside the other, is
    // searched once.
    let mut seen: HashSet<PathBuf> = HashSet::new();
    for root in roots {
        let (files, partial) = markdown_files(root);
        results.partial |= partial;
        for path in files {
            if results.match_count() >= MAX_MATCHES {
                results.truncated = true;
                break;
            }
            let canonical = crate::paths::canonical(&path).unwrap_or_else(|_| path.clone());
            if !seen.insert(canonical.clone()) {
                continue;
            }
            let document = by_path.get(canonical.as_path()).copied();
            let text = match document {
                Some(document) => {
                    searched.insert(document.id);
                    Cow::Borrowed(document.text.as_str())
                }
                // A file that cannot be read as text holds nothing to find.
                None => match read_markdown_file(&path) {
                    Ok(text) => Cow::Owned(text),
                    Err(_) => continue,
                },
            };
            let lines = find(&text, &mut results);
            if lines.is_empty() {
                continue;
            }
            let name = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            results.files.push(FileMatches {
                path,
                name,
                open: document.map(|document| document.id),
                lines,
            });
        }
    }
    for document in open {
        if searched.contains(&document.id) {
            continue;
        }
        if results.match_count() >= MAX_MATCHES {
            results.truncated = true;
            break;
        }
        let lines = find(&document.text, &mut results);
        if lines.is_empty() {
            continue;
        }
        results.files.push(FileMatches {
            path: document.path.clone().unwrap_or_default(),
            name: document.title.clone(),
            open: Some(document.id),
            lines,
        });
    }
    results
}

/// The key that shows the search from anywhere, as this system writes it,
/// on a cap of its own tone with no line around it. `None` where the
/// command has been left without a key.
fn search_key(window: &Window, cx: &App) -> Option<AnyElement> {
    let key = Kbd::binding_for_action(&SearchFolder, Some(WORKSPACE_CONTEXT), window)?;
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    Some(
        h_flex()
            .id("search-key")
            .test_support()
            .gap_2()
            .text_xs()
            .text_color(muted.opacity(0.72))
            .child(
                h_flex()
                    .h(px(22.))
                    .px_2()
                    .rounded(theme.radius)
                    .bg(theme.sidebar_accent)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(key.appearance(false)),
            )
            .child("随时到这里")
            .into_any_element(),
    )
}

/// What was looked for, cut where it would run to more than a line of the
/// pane: all of it is in the field above.
fn shortened(query: &str) -> Cow<'_, str> {
    const MOST: usize = 8;
    match query.char_indices().nth(MOST) {
        Some((at, _)) => Cow::Owned(format!("{}…", &query[..at])),
        None => Cow::Borrowed(query),
    }
}

/// What is said where a folder was read in part.
pub(super) fn partial_note() -> String {
    format!("文件夹太大，只读了一部分：最多 {MAX_ENTRIES} 个文件、{MAX_DEPTH} 层")
}

impl Workspace {
    /// What the last search of the folder found.
    pub fn search_results(&self) -> &SearchResults {
        &self.sidebar.search.results
    }

    /// Shows the search tab with the caret in its field.
    pub fn show_folder_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar.visible = true;
        self.sidebar.tab = SidebarTab::Search;
        self.save_settings();
        self.sidebar.search.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    /// Searches the folder for `query`, as typing it into the field does.
    pub fn search_folder_for(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_folder_search(window, cx);
        let query = query.to_string();
        self.sidebar
            .search
            .input
            .update(cx, |input, cx| input.set_value(query, window, cx));
        self.schedule_search(cx);
    }

    fn on_search_input(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
            self.schedule_search(cx);
        }
    }

    /// Searches for what the field holds, once typing pauses: the folder,
    /// and the open documents that are not of it. With no folder those are
    /// all that is searched.
    pub(super) fn schedule_search(&mut self, cx: &mut Context<Self>) {
        let query = self.sidebar.search.input.read(cx).value().to_string();
        if query.trim().is_empty() {
            self.sidebar.search.task = None;
            self.show_search_results(SearchResults::default(), cx);
            return;
        }
        let folders = self.folders();
        // Open documents are searched as they are now, saved or not.
        let open: Vec<OpenText> = self
            .documents
            .iter()
            .map(|open| {
                let document = open.document.read(cx);
                OpenText {
                    id: open.document.entity_id().as_u64(),
                    path: document.path().map(Path::to_path_buf),
                    title: document.title().to_string(),
                    text: document.text(cx).to_string(),
                }
            })
            .collect();

        self.sidebar.search.searching = true;
        // Replacing the task drops a search still under way.
        self.sidebar.search.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let results = cx
                .background_executor()
                .spawn(async move { search_notes(&folders, &query, &open) })
                .await;
            _ = this.update(cx, |this, cx| this.show_search_results(results, cx));
        }));
        cx.notify();
    }

    fn show_search_results(&mut self, results: SearchResults, cx: &mut Context<Self>) {
        let search = &mut self.sidebar.search;
        search.rows = results
            .files
            .iter()
            .enumerate()
            .flat_map(|(file, matches)| {
                std::iter::once(Row::File(file))
                    .chain((0..matches.lines.len()).map(move |line| Row::Line(file, line)))
            })
            .collect();
        search.results = results;
        search.searching = false;
        search.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// Opens the file of a search result and goes to the matching line.
    pub fn open_search_match(
        &mut self,
        file: usize,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(matches) = self.sidebar.search.results.files.get(file) else {
            return;
        };
        let Some(found) = matches.lines.get(line) else {
            return;
        };
        let (range, line) = (found.range.clone(), found.line);
        // A document never saved has no file to open: it is shown, if it
        // is still open.
        if matches.path.as_os_str().is_empty() {
            let open = matches.open.and_then(|id| {
                self.documents
                    .iter()
                    .position(|open| open.document.entity_id().as_u64() == id)
            });
            if let Some(ix) = open {
                self.activate(ix, window, cx);
                self.reveal_range(range, line, window, cx);
            }
            return;
        }
        // A file found in the folder and not open yet is opened as one of
        // the folder's.
        let of_folder = self.sidebar.holds(Some(&matches.path));
        self.open_file_at(
            matches.path.clone(),
            Some((range, line)),
            of_folder,
            window,
            cx,
        );
    }

    /// The search tab: the field, and under it what was found, line by
    /// line. With nothing to list the pane says so in its middle, as the
    /// other panes of the sidebar do: before anything is asked for, what
    /// would be searched; and after, that it was searched and held none.
    pub(super) fn render_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let search = &self.sidebar.search;
        let asked = !search.input.read(cx).value().trim().is_empty();
        let muted = cx.theme().muted_foreground;
        let field = pane_head().pl_1().pr_1p5().child(
            // A field in the page's color, like the wells the sidebar's
            // tabs sit in, rather than an outlined one.
            div().flex_1().min_w_0().child(
                Input::new(&search.input)
                    .small()
                    .bordered(false)
                    .prefix(Icon::new(IconName::Search).small().text_color(muted))
                    .cleanable(true),
            ),
        );
        let body = if !asked {
            self.render_search_invitation(window, cx)
        } else if !search.searching && search.results.files.is_empty() {
            self.render_nothing_found(cx)
        } else {
            self.render_search_results(cx)
        };
        v_flex()
            .size_full()
            .child(field)
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    /// What a search looks through, as it is said in the middle of a
    /// sentence: the notes of the folders that are open, and the documents
    /// that are.
    fn search_scope(&self) -> String {
        match &self.sidebar.folder {
            Some(_) if self.sidebar.folders.len() > 1 => format!(
                "打开的 {} 个文件夹里的所有笔记和打开的文档",
                self.sidebar.folders.len()
            ),
            Some(folder) => {
                let folder = super::sidebar::folder_name(folder);
                format!("“{folder}”里的所有笔记和打开的文档")
            }
            None => "打开的文档".to_string(),
        }
    }

    /// Before anything is typed: what the field is for, what would be
    /// searched, and the key that brings the caret here from anywhere.
    /// With no folder there is less to search than there could be, and
    /// the way to more stands where the key would.
    fn render_search_invitation(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (about, action) = match &self.sidebar.folder {
            Some(_) => (self.search_scope(), search_key(window, cx)),
            None => (
                "现在只有打开的文档。打开文件夹，里面的笔记也一起找".to_string(),
                Some(open_folder_button().into_any_element()),
            ),
        };
        empty_state(
            "search-summary",
            Icon::default().data(RAIL_SEARCH),
            "在笔记里查找文字",
            Some(about.into()),
            action,
            cx,
        )
        .size_full()
        .test_support()
        .into_any_element()
    }

    /// A search that found nothing: what was looked for, and where, so
    /// that it is plain the looking was done.
    fn render_nothing_found(&self, cx: &mut Context<Self>) -> AnyElement {
        let results = &self.sidebar.search.results;
        let mut about = format!("找过了{}", self.search_scope());
        if results.partial {
            about = format!("{about}（{}）", partial_note());
        }
        empty_state(
            "search-nothing",
            Icon::default().data(SEARCH_NONE),
            // On a line of its own: run on from the words before it, it
            // was broken wherever the pane happened to end.
            format!("没有找到\n“{}”", shortened(&results.query)),
            Some(about.into()),
            None,
            cx,
        )
        .size_full()
        .test_support()
        .into_any_element()
    }

    /// What was found: how much of it, and the lines.
    fn render_search_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let search = &self.sidebar.search;
        let summary = if search.searching {
            "正在搜索…".to_string()
        } else {
            let found = format!(
                "{} 个文件，{} 处",
                search.results.files.len(),
                search.results.match_count()
            );
            match (search.results.truncated, search.results.partial) {
                (true, _) => format!("{found}（结果太多，只列出一部分）"),
                (false, true) => format!("{found}（{}）", partial_note()),
                (false, false) => found,
            }
        };
        let workspace = cx.weak_entity();
        v_flex()
            .size_full()
            .child(
                // Not cut short: it may say that not all was searched.
                div()
                    .id("search-summary")
                    .test_support()
                    .flex_shrink_0()
                    .px_3()
                    .py_1p5()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(summary),
            )
            .child(
                div().flex_1().min_h_0().child(
                    uniform_list("search-results", search.rows.len(), move |rows, _, cx| {
                        workspace
                            .update(cx, |this, cx| this.render_search_rows(rows, cx))
                            .unwrap_or_default()
                    })
                    .track_scroll(&search.scroll)
                    .size_full(),
                ),
            )
            .into_any_element()
    }

    fn render_search_rows(&self, rows: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let search = &self.sidebar.search;
        let theme = cx.theme();
        let hover = theme.sidebar_accent.opacity(0.6);
        // A row is as wide as the list; what it shows is inset from that.
        let row_frame = |id: ElementId| {
            div()
                .id(id)
                .h(ROW_HEIGHT)
                .w_full()
                .flex()
                .items_center()
                .rounded(theme.radius)
                .text_sm()
                .hover(|style| style.bg(hover))
        };
        rows.filter_map(|ix| {
            let row = *search.rows.get(ix)?;
            let element = match row {
                Row::File(file) => {
                    let matches = search.results.files.get(file)?;
                    row_frame(("search-file", ix).into())
                        .px_2()
                        .gap_1p5()
                        .child(
                            Icon::new(IconName::FileText)
                                .small()
                                .text_color(theme.muted_foreground),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(matches.name.clone()),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(matches.lines.len().to_string()),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_search_match(file, 0, window, cx);
                        }))
                }
                Row::Line(file, line) => {
                    let found = search.results.files.get(file)?.lines.get(line)?;
                    // The words searched for stand out of the line they are in.
                    let marked = HighlightStyle {
                        color: Some(theme.sidebar_foreground),
                        font_weight: Some(FontWeight::SEMIBOLD),
                        background_color: Some(theme.primary.opacity(0.16)),
                        ..HighlightStyle::default()
                    };
                    row_frame(("search-line", ix).into())
                        // Under the name of its file, past the icon.
                        .pl(px(30.))
                        .pr_2()
                        .text_color(theme.muted_foreground)
                        .child(
                            div().flex_1().min_w_0().truncate().child(
                                StyledText::new(found.excerpt.clone())
                                    .with_highlights([(found.highlight.clone(), marked)]),
                            ),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_search_match(file, line, window, cx);
                        }))
                }
            };
            // The list lays its rows out edge to edge.
            Some(div().w_full().px_1().child(element).into_any_element())
        })
        .collect()
    }
}
