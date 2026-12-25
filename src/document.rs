//! One open Markdown file: its source editor, its rendered preview and the
//! state derived from the text.

use std::{
    borrow::Cow,
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context as _, Result};
use futures::channel::oneshot;
use gpui_kit::component::{
    input::{EditorState, InputEditsEvent, InputEvent, Rope, RopeExt as _, TabSize},
    text::TextViewState,
};
use gpui_kit::*;

use crate::{
    markdown::{self, BlockMap, Change, DocumentStats, History, OutlineHeading, TextEdit},
    settings::{LineEndings, Settings},
};

/// How long typing must pause before the preview and outline catch up.
const REFRESH_DEBOUNCE: Duration = Duration::from_millis(60);

/// How long typing must pause for what follows to be an undo step of its own.
const UNDO_STEP_PAUSE: Duration = Duration::from_millis(600);

/// How the lines of a file end.
///
/// The editors hold every line ending as a line feed alone: what is typed,
/// and what the commands put in, ends lines that way, and a file whose
/// lines end otherwise would come out with some of each. The file's own
/// way is remembered when it is read and put back when it is written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
}

impl LineEnding {
    /// The way most lines of `text` end.
    pub fn of(text: &str) -> Self {
        let with_return = text.matches("\r\n").count();
        let all = text.matches('\n').count();
        if with_return > 0 && with_return * 2 >= all {
            Self::CrLf
        } else {
            Self::Lf
        }
    }

    /// What it is called where it is shown.
    pub fn name(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
        }
    }

    /// `text`, whose lines end in line feeds, as it is written to a file.
    fn written(self, text: &str) -> Cow<'_, str> {
        match self {
            Self::Lf => Cow::Borrowed(text),
            Self::CrLf => Cow::Owned(text.replace('\n', "\r\n")),
        }
    }
}

/// `text` as the editors hold it: every line ending in a line feed alone.
pub fn with_plain_line_endings(text: &str) -> Cow<'_, str> {
    if text.contains("\r\n") {
        Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// What a file was like when a document last read or wrote it: enough to
/// tell, without reading it, that something else has written it since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskStamp {
    modified: Option<SystemTime>,
    length: u64,
    /// Which file it is, whatever it is called: see [`file_id`].
    file: Option<(u64, u64)>,
}

impl DiskStamp {
    /// The file at `path` as it is now, if there is one.
    pub fn of(path: &Path) -> Option<Self> {
        let file = std::fs::metadata(path).ok()?;
        Some(Self {
            modified: file.modified().ok(),
            length: file.len(),
            file: file_id(&file),
        })
    }
}

/// Which file `file` is, so that it is known again under another name: the
/// disk it is on and its number there. Where the system does not say, none.
#[cfg(unix)]
fn file_id(file: &std::fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt as _;
    Some((file.dev(), file.ino()))
}

#[cfg(not(unix))]
fn file_id(_: &std::fs::Metadata) -> Option<(u64, u64)> {
    None
}

/// What became of a document's file that is no longer where it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gone {
    /// It was renamed, in the folder it was in, to this.
    Renamed(PathBuf),
    /// It is nowhere to be found: deleted, moved to the trash or to
    /// another folder.
    Deleted,
    /// Its folder is not there either: a drive taken out, the folder
    /// renamed or moved. The file may well be back with it, and the
    /// document stays.
    FolderAway,
}

/// Whether nothing is at `path`.
fn is_missing(path: &Path) -> bool {
    matches!(std::fs::metadata(path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
}

/// Whether the file at `path` is gone from a folder that is still there:
/// deleted, as far as can be told, and not away with its folder.
pub fn is_deleted(path: &Path) -> bool {
    is_missing(path) && !path.parent().is_some_and(is_missing)
}

/// What became of the file that was at `path`, as `known` says it was:
/// `None` while it is still there, or where whether it is cannot be told.
fn where_it_went(path: &Path, known: DiskStamp) -> Option<Gone> {
    if !is_missing(path) {
        return None;
    }
    if path.parent().is_some_and(is_missing) {
        return Some(Gone::FolderAway);
    }
    let renamed = known.file.and_then(|file| {
        std::fs::read_dir(path.parent()?)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .find(|other| {
                std::fs::metadata(other)
                    .ok()
                    .and_then(|other| file_id(&other))
                    == Some(file)
            })
    });
    Some(renamed.map_or(Gone::Deleted, Gone::Renamed))
}

/// Emitted when something the window chrome shows has changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentEvent {
    /// The text, and with it the outline, statistics or dirty state.
    Changed,
    /// The file was written, possibly under a new path.
    Saved,
}

pub struct Document {
    path: Option<PathBuf>,
    /// What a document never saved is called until it is, to tell one from
    /// another: 未命名1.md, 未命名2.md. Given by the window, which knows
    /// which numbers are taken; see [`untitled_name`].
    untitled_name: Option<SharedString>,
    editor: Entity<EditorState>,
    preview: Entity<TextViewState>,
    /// The text as last read from or written to disk.
    saved_text: SharedString,
    is_dirty: bool,
    /// How the lines of the file end; see [`LineEnding`].
    line_ending: LineEnding,
    /// The file as it was when last read or written here.
    disk: Option<DiskStamp>,
    /// What was found of the file not being where it was, while the
    /// document stays: deleted while there were changes here not saved,
    /// which saving puts back where it was, or away with its folder.
    gone: Option<Gone>,
    /// How many writes of the file are under way. Meanwhile it is this
    /// document that is changing the file, and nothing else is looked for.
    writing: usize,
    /// Set while the text is replaced by what the file holds, which is not
    /// a change of the user's.
    reloading: bool,
    outline: Vec<OutlineHeading>,
    /// The source lines of each row the preview shows now.
    blocks: BlockMap,
    /// Works out the rows of the latest text off the main thread, which
    /// for a long document opened just now takes the parser tens of
    /// milliseconds, and then hands the preview the text. See
    /// [`Self::show`].
    mapping: Option<Task<()>>,
    /// What the preview was handed and has not parsed yet, oldest first.
    /// Text handed to it while it parses the text before is parsed next,
    /// and of text only added to, each parse lands in turn.
    coming: VecDeque<Coming>,
    /// The text the preview was last given. It shows this until it is
    /// given the next, and where it says things are is said of this.
    previewed: SharedString,
    /// How what the preview shows differs from that text: it is given the
    /// text with an empty paragraph for each blank line left on purpose,
    /// and a place it names is a place in that. See
    /// [`markdown::show_blank_lines`].
    preview_spacing: markdown::Spaced,
    stats: DocumentStats,
    refresh: Option<Task<()>>,
    /// Every change to the text, whichever view made it. The source editor
    /// undoes with its own history; the live view, whose block editors come
    /// and go, undoes with this one.
    history: History,
    /// The text as of the last change logged, to tell what a change replaced.
    logged_text: Rope,
    last_change_at: Option<Instant>,
    /// Set while undo or redo rewrites the text, which is not logged again.
    replaying: bool,
    /// The file a Save As that is under way is moving the document to.
    /// Until that is done the document's path is still its old one, and a
    /// save asked for meanwhile would go there: it follows this instead.
    moving_to: Option<PathBuf>,
    /// Ends when the write last asked for is over. The next one waits for
    /// it: the file is written in the order the saves were asked for, and
    /// ends up holding the text of the last.
    last_write: Option<oneshot::Receiver<()>>,
    _subscriptions: Vec<Subscription>,
}

/// What the preview is to show next: handed to it, and being parsed by it.
struct Coming {
    /// The text it was handed, which its parse is known by when it lands.
    shown: SharedString,
    /// The rows it will show then.
    blocks: BlockMap,
}

impl EventEmitter<DocumentEvent> for Document {}

impl Document {
    /// Creates a document showing `text`, which is what `path` holds on disk.
    ///
    /// `preview_extensions` are what its preview will be drawn with (see
    /// `preview::preview_extensions`): its text is parsed with them.
    pub fn new(
        path: Option<PathBuf>,
        text: impl Into<SharedString>,
        preview_extensions: gpui_kit::component::text::MarkdownExtensions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let read: SharedString = text.into();
        let line_ending = LineEnding::of(&read);
        let text: SharedString = match with_plain_line_endings(&read) {
            Cow::Borrowed(_) => read,
            Cow::Owned(plain) => plain.into(),
        };
        let disk = path.as_deref().and_then(DiskStamp::of);
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .line_number(false)
                .soft_wrap(true)
                .folding(false)
                .indent_guides(false)
                .tab_size(TabSize {
                    tab_size: 2,
                    hard_tabs: false,
                })
                // The window draws the fields of its own search, and
                // has the editor look; see `workspace::find`.
                .searchable(false)
                .scroll_beyond_last_line(Some(8))
                .placeholder("开始写作…")
                .default_value(text.clone())
        });
        let mut preview_spacing = markdown::show_blank_lines(&text);
        let shown = std::mem::take(&mut preview_spacing.text);
        let shown = markdown::for_parser(&shown, true);
        // Given what it will be drawn with before its text: told of it only
        // when first drawn, it would parse the text again then.
        let preview = cx.new(|cx| {
            let mut preview = TextViewState::markdown("", cx);
            preview.set_markdown_extensions(std::sync::Arc::new(preview_extensions), cx);
            preview.set_text(&shown, cx);
            preview
        });

        let _subscriptions = vec![
            cx.subscribe_in(&editor, window, Self::on_editor_event),
            cx.subscribe_in(&editor, window, Self::on_editor_edits),
            // The preview says so when its parse of new text has landed,
            // before it is drawn with it.
            cx.observe(&preview, |this, _, cx| this.rows_landed(cx)),
        ];
        let logged_text = editor.read(cx).text().clone();

        let mut this = Self {
            path,
            untitled_name: None,
            editor,
            preview,
            outline: markdown::extract_outline(&text),
            blocks: BlockMap::default(),
            mapping: None,
            coming: VecDeque::new(),
            previewed: text.clone(),
            preview_spacing,
            stats: DocumentStats::of(&text),
            saved_text: text,
            is_dirty: false,
            line_ending,
            disk,
            gone: None,
            writing: 0,
            reloading: false,
            refresh: None,
            history: History::default(),
            logged_text,
            last_change_at: None,
            replaying: false,
            moving_to: None,
            last_write: None,
            _subscriptions,
        };
        this.show(this.saved_text.clone(), cx);
        this
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Where a save goes: the file the document is being moved to by a
    /// Save As still under way, or else its own.
    pub fn save_target(&self) -> Option<&Path> {
        self.moving_to.as_deref().or(self.path.as_deref())
    }

    /// The file name, or for a document never saved what it is called
    /// until it is.
    pub fn title(&self) -> SharedString {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned().into())
            .or_else(|| self.untitled_name.clone())
            .unwrap_or_else(|| "未命名".into())
    }

    /// Calls a document never saved `name` until it is.
    pub fn set_untitled_name(&mut self, name: impl Into<SharedString>) {
        self.untitled_name = Some(name.into());
    }

    /// The directory relative links and images resolve against.
    pub fn base_dir(&self) -> Option<&Path> {
        self.path.as_deref().and_then(Path::parent)
    }

    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    pub fn preview(&self) -> &Entity<TextViewState> {
        &self.preview
    }

    pub fn is_dirty(&self) -> bool {
        self.is_dirty
    }

    /// Whether the file is being written, or the document moved to another
    /// by a Save As, just now: a write under way goes to where it began.
    pub fn is_writing(&self) -> bool {
        self.writing > 0 || self.moving_to.is_some()
    }

    /// Takes `path` as where the file is, now that it has been moved there
    /// whole, as a rename does: what it holds is what it held.
    pub fn moved_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.disk = DiskStamp::of(&path).or(self.disk);
        self.path = Some(path);
        self.gone = None;
        cx.emit(DocumentEvent::Saved);
        cx.notify();
    }

    /// Whether this is an untouched, never saved document that opening a
    /// file may replace.
    /// How the lines of the file end, which is how they are written back.
    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    /// What the file holds now, with what it is like, if something else has
    /// written it since this document last read or wrote it. Looked up off
    /// the main thread: the file is only read where it looks different.
    /// What became of the file, if it is no longer where it was: renamed,
    /// or nowhere to be found. Nothing is looked for while this document
    /// is writing it or has never had it.
    pub fn gone_from_disk(&self, cx: &App) -> Task<Option<Gone>> {
        let (Some(path), Some(known), false) = (self.path.clone(), self.disk, self.is_writing())
        else {
            return Task::ready(None);
        };
        cx.background_spawn(async move { where_it_went(&path, known) })
    }

    /// Whether the file was found not to be where it was, and the document
    /// stayed: see [`Document::gone`].
    pub fn is_gone(&self) -> bool {
        self.gone.is_some()
    }

    /// What was found of the file not being where it was, while the
    /// document stays: [`Gone::Deleted`] while there were changes here not
    /// saved (saving puts the file back), or [`Gone::FolderAway`].
    pub fn gone(&self) -> Option<&Gone> {
        self.gone.as_ref()
    }

    pub fn set_gone(&mut self, gone: Option<Gone>, cx: &mut Context<Self>) {
        if self.gone != gone {
            self.gone = gone;
            cx.notify();
        }
    }

    pub fn changed_on_disk(&self, cx: &App) -> Task<Option<(String, DiskStamp)>> {
        let (Some(path), Some(known), 0) = (self.path.clone(), self.disk, self.writing) else {
            return Task::ready(None);
        };
        cx.background_spawn(async move {
            let now = DiskStamp::of(&path)?;
            if now == known {
                return None;
            }
            Some((read_markdown_file(&path).ok()?, now))
        })
    }

    /// Whether `read`, as a file holds it, is the text this document was
    /// last read from or written with: a file written again with what it
    /// held has not changed.
    pub fn is_saved_text(&self, read: &str) -> bool {
        with_plain_line_endings(read) == self.saved_text.as_ref()
    }

    /// Notes that the file is now as `stamp` says, and that the document
    /// is to stay as it is: the user's, over what something else wrote.
    pub fn keep_over_disk(&mut self, stamp: DiskStamp) {
        self.disk = Some(stamp);
    }

    /// Takes `read`, what the file now holds, as the text. The caret stays
    /// as near to where it was as the new text lets it. The change can be
    /// undone like any other, which brings back what was here.
    pub fn reload(
        &mut self,
        read: &str,
        stamp: DiskStamp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line_ending = LineEnding::of(read);
        self.disk = Some(stamp);
        let text: SharedString = with_plain_line_endings(read).into_owned().into();
        self.saved_text = text.clone();
        self.is_dirty = false;
        if self.editor.read(cx).value() != text {
            self.reloading = true;
            self.editor.update(cx, |editor, cx| {
                let caret = editor.cursor().min(text.len());
                editor.set_value(text.clone(), window, cx);
                let caret = (0..=caret)
                    .rev()
                    .find(|offset| text.is_char_boundary(*offset))
                    .unwrap_or_default();
                editor.set_selected_range(caret..caret, cx);
            });
            self.text_set_whole(cx);
        }
        cx.emit(DocumentEvent::Saved);
        cx.notify();
    }

    /// Makes `draft` the text, as changes that are not saved: what was in
    /// the document when the app was last used and never written to a file.
    pub fn restore_draft(&mut self, draft: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.read(cx).value() == draft {
            return;
        }
        let draft = draft.to_string();
        self.editor
            .update(cx, |editor, cx| editor.set_value(draft, window, cx));
        self.text_set_whole(cx);
        // At once, and not when the editor's event arrives: until then the
        // document would pass for one nothing was written in.
        self.is_dirty = true;
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    pub fn is_pristine(&self) -> bool {
        self.path.is_none() && !self.is_dirty && self.saved_text.is_empty()
    }

    pub fn outline(&self) -> &[OutlineHeading] {
        &self.outline
    }

    /// The source lines of each top-level block, as the preview lays them
    /// out: of the rows it shows now, which are of the text of a moment
    /// ago while [`Self::preview_is_behind`].
    pub fn blocks(&self) -> &BlockMap {
        &self.blocks
    }

    pub fn stats(&self) -> DocumentStats {
        self.stats
    }

    /// A file name to offer when saving: the current one, or one made from
    /// the first heading.
    pub fn suggested_file_name(&self) -> String {
        if let Some(name) = self.path.as_deref().and_then(Path::file_name) {
            return name.to_string_lossy().into_owned();
        }
        let stem: String = self
            .outline
            .first()
            .map(|heading| heading.title.as_str())
            .unwrap_or_default()
            .chars()
            .filter(|ch| !matches!(ch, '/' | ':' | '\\') && !ch.is_control())
            .take(60)
            .collect();
        let stem = stem.trim();
        if stem.is_empty() {
            self.untitled_name
                .as_ref()
                .map_or_else(|| "未命名.md".to_string(), ToString::to_string)
        } else {
            format!("{stem}.md")
        }
    }

    pub fn text(&self, cx: &App) -> SharedString {
        self.editor.read(cx).value()
    }

    fn on_editor_event(
        &mut self,
        _: &Entity<EditorState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                if std::mem::take(&mut self.reloading) {
                    // The text is what the file holds: nothing is unsaved.
                    self.schedule_refresh(cx);
                    return;
                }
                if !self.is_dirty {
                    // Shown at once; `refresh` settles it against the saved text.
                    self.is_dirty = true;
                    cx.emit(DocumentEvent::Changed);
                }
                self.schedule_refresh(cx);
            }
            InputEvent::PressEnter { secondary, shift } if !secondary && !shift => {
                let (text, cursor) = {
                    let editor = self.editor.read(cx);
                    (editor.value(), editor.cursor())
                };
                if let Some(edit) = markdown::continue_list(&text, cursor) {
                    self.apply_edit(edit, window, cx);
                }
            }
            _ => {}
        }
    }

    /// After the editor was given its text whole (`set_value`), which it
    /// reports as no change: what the next change is read against.
    fn text_set_whole(&mut self, cx: &mut Context<Self>) {
        self.logged_text = self.editor.read(cx).text().clone();
    }

    /// Logs what each change replaced, so the live view can undo it.
    fn on_editor_edits(
        &mut self,
        _: &Entity<EditorState>,
        event: &InputEditsEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        for (edit, after) in event.edits() {
            let before = std::mem::replace(&mut self.logged_text, after.clone());
            // A change is read against the text it was made to. One that
            // does not fit the text logged before it is not logged: the
            // text was set some other way, and what it replaced is not
            // known.
            let fits = edit.start_byte <= edit.old_end_byte
                && edit.start_byte <= edit.new_end_byte
                && edit.old_end_byte <= before.len()
                && edit.new_end_byte <= after.len()
                && before.len() - (edit.old_end_byte - edit.start_byte)
                    == after.len() - (edit.new_end_byte - edit.start_byte)
                && [edit.start_byte, edit.old_end_byte]
                    .iter()
                    .all(|&at| before.is_char_boundary(at))
                && [edit.start_byte, edit.new_end_byte]
                    .iter()
                    .all(|&at| after.is_char_boundary(at));
            if self.replaying || !fits {
                continue;
            }
            // An edit may span far more than it changed: committing an input
            // method's composition reports the whole text as replaced.
            let old = before.slice(edit.start_byte..edit.old_end_byte).to_string();
            let new = after.slice(edit.start_byte..edit.new_end_byte).to_string();
            let joins_previous = self
                .last_change_at
                .is_some_and(|at| at.elapsed() < UNDO_STEP_PAUSE);
            self.last_change_at = Some(Instant::now());
            self.history
                .record(Change::between(edit.start_byte, &old, &new), joins_previous);
        }
    }

    /// Ends the current undo step once the changes made so far have been
    /// logged: the next change starts a new one.
    pub fn seal_history(&mut self, cx: &mut Context<Self>) {
        // Changes are logged from events, which are still queued here.
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            _ = this.update(cx, |this, _| this.history.seal());
        });
    }

    /// Makes the change about to be made part of the latest undo step.
    pub fn glue_history(&mut self) {
        self.history.glue();
    }

    /// Makes whatever change follows those made so far part of the same
    /// undo step as the latest of them.
    pub fn glue_next_change(&mut self, cx: &mut Context<Self>) {
        // As in `seal_history`: the changes made so far are logged first.
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            _ = this.update(cx, |this, _| this.history.glue());
        });
    }

    /// Takes back the latest step of the document's own history. Returns the
    /// offset the caret belongs at afterwards.
    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let changes = self.history.undo()?;
        Some(self.replay(changes, window, cx))
    }

    /// Makes the step last taken back again.
    pub fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let changes = self.history.redo()?;
        Some(self.replay(changes, window, cx))
    }

    fn replay(
        &mut self,
        changes: Vec<Change>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        self.replaying = true;
        let mut caret = self.editor.read(cx).cursor();
        for change in changes {
            let range = change.start..change.start + change.old.len();
            let current = self.editor.read(cx).text().clone();
            if range.end > current.len() || current.slice(range.clone()) != change.old.as_str() {
                // The log no longer describes this text; better to stop than
                // to overwrite something else.
                self.history = History::default();
                break;
            }
            caret = change.end();
            self.apply_edit(
                TextEdit {
                    range,
                    replacement: change.new,
                    selection: caret..caret,
                },
                window,
                cx,
            );
        }
        // The editor's change events are queued behind this call. Logging
        // resumes once they have been delivered.
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            _ = this.update(cx, |this, _| this.replaying = false);
        });
        caret
    }

    fn schedule_refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REFRESH_DEBOUNCE).await;
            _ = this.update(cx, |this, cx| this.refresh(cx));
        }));
    }

    /// Brings the preview, outline, statistics and dirty state up to the
    /// editor's text. This happens by itself shortly after every change;
    /// call it to not wait. The preview has the text a moment later: see
    /// [`Self::show`].
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh = None;
        let text = self.editor.read(cx).value();
        self.outline = markdown::extract_outline(&text);
        self.stats = DocumentStats::of(&text);
        self.show(text.clone(), cx);
        self.is_dirty = text != self.saved_text;
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    /// Has the preview show `text`, once it is known which rows that makes.
    ///
    /// The preview keeps a list with a row for each top-level block. Told
    /// nothing, it finds on being drawn that the number of rows changed,
    /// and starts the list over: at the top of the document, whatever was
    /// showing. So the rows are worked out first, off the main thread, and
    /// only then is the preview handed the text; when its own parse of it
    /// lands, [`Self::rows_landed`] tells the list which rows changed. A
    /// later call takes the place of one still under way, whose rows would
    /// be of older text.
    fn show(&mut self, text: SharedString, cx: &mut Context<Self>) {
        // The rows of the text of a moment ago: nearly all of them are
        // rows of this text too, and are not parsed again.
        let before = self
            .coming
            .back()
            .map_or(&self.blocks, |coming| &coming.blocks)
            .clone();
        let parse = cx.background_spawn({
            let text = text.clone();
            async move {
                let mut spacing = markdown::show_blank_lines(&text);
                let blocks = BlockMap::parse_spaced(&spacing, Some(&before));
                // Only the way back is kept: the preview holds the text
                // itself.
                let shown = std::mem::take(&mut spacing.text);
                // A rule that opens the document is not the start of
                // frontmatter.
                let shown: SharedString = match markdown::for_parser(&shown, true) {
                    Cow::Borrowed(_) => shown.into(),
                    Cow::Owned(read) => read.into(),
                };
                (spacing, shown, blocks)
            }
        });
        self.mapping = Some(cx.spawn(async move |this, cx| {
            let (spacing, shown, blocks) = parse.await;
            _ = this.update(cx, |this, cx| {
                this.mapping = None;
                this.preview_spacing = spacing;
                this.previewed = text;
                this.preview
                    .update(cx, |preview, cx| preview.set_text(&shown, cx));
                this.coming.push_back(Coming { shown, blocks });
                // It may show that text already.
                this.rows_landed(cx);
                cx.notify();
            });
        }));
    }

    /// Once the preview has parsed the text it was last handed: replaces
    /// the rows of its list that changed, before it is drawn, and takes
    /// the map of the rows it shows from now on.
    ///
    /// The list keeps what it is not told of: the place it is scrolled
    /// to, and where that was among the rows replaced, it is put back as
    /// near as there is a row.
    fn rows_landed(&mut self, cx: &mut Context<Self>) {
        if self.coming.is_empty() {
            return;
        }
        let preview = self.preview.read(cx);
        let showing = preview.rendered_text();
        // The latest it was handed that it shows: what it was handed
        // before that, it has passed over or shown and gone on from.
        let Some(landed) = self
            .coming
            .iter()
            .rposition(|coming| coming.shown.as_ref() == showing.source())
        else {
            return;
        };
        let list = preview.list_state().clone();
        let Some(Coming { blocks, .. }) = self.coming.drain(..=landed).next_back() else {
            return;
        };
        let rows = list.item_count();
        // Only a list that has the rows of the map so far is known well
        // enough to be told what changed. One the preview has brought in
        // step itself, as it does for text added at the end, is left as it
        // is; any other is started over by the preview, as it was before.
        if rows > 0 && rows == self.blocks.len() && rows != blocks.len() {
            let (replaced, by) = self.blocks.rows_replaced_in(&blocks);
            let top = list.logical_scroll_top();
            list.splice(replaced.clone(), by);
            if replaced.contains(&top.item_ix) {
                let last = (replaced.start + by).saturating_sub(1).max(replaced.start);
                list.scroll_to(ListOffset {
                    item_ix: top.item_ix.min(last),
                    offset_in_item: top.offset_in_item,
                });
            }
        }
        self.blocks = blocks;
        cx.notify();
    }

    /// Whether the preview has yet to show the text as it is now: a
    /// change is waiting to be shown, or on its way there. Until it has,
    /// a line of the text is not known to be in the row the map says.
    pub fn preview_is_behind(&self) -> bool {
        self.refresh.is_some() || self.mapping.is_some() || !self.coming.is_empty()
    }

    /// Applies a formatting edit as one undoable change.
    pub fn apply_edit(&mut self, edit: TextEdit, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.set_selected_range(edit.range, cx);
            editor.replace(edit.replacement, window, cx);
            editor.set_selected_range(edit.selection, cx);
        });
    }

    /// Makes `text` the document's text, as one change of its own, which
    /// undo takes back whole. Only what differs is replaced, so the caret
    /// and what is around it stay where they were.
    pub fn take_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (now, caret) = {
            let editor = self.editor.read(cx);
            (editor.value(), editor.cursor())
        };
        if now.as_ref() == text {
            return;
        }
        let edit = markdown::edit_between(&now, text, caret);
        // Apart from what was typed just before, and from what is typed
        // next.
        self.seal_history(cx);
        self.apply_edit(edit, window, cx);
        self.seal_history(cx);
    }

    /// Selects the paragraph the caret is in: the lines around it that are
    /// not blank. On a blank line, nothing changes.
    pub fn select_paragraph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, caret) = {
            let editor = self.editor.read(cx);
            (editor.value(), editor.cursor())
        };
        let Some(paragraph) = markdown::paragraph_at(&text, caret) else {
            return;
        };
        self.editor.update(cx, |editor, cx| {
            editor.set_selected_range(paragraph, cx);
            editor.focus(window, cx);
        });
    }

    /// Runs a formatting command against the current text and selection.
    pub fn format(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        command: impl FnOnce(&str, std::ops::Range<usize>) -> TextEdit,
    ) {
        let (text, selection) = {
            let editor = self.editor.read(cx);
            (editor.value(), editor.selected_range())
        };
        self.apply_edit(command(&text, selection), window, cx);
        self.editor
            .update(cx, |editor, cx| editor.focus(window, cx));
    }

    /// Checks or unchecks the task whose `[ ]` the preview has at `marker`.
    /// Returns whether it did.
    ///
    /// The preview catches up with typing a moment later. A click in that
    /// moment is on a checkbox of the text as it was, and `marker` is where
    /// the `[ ]` was then; now something else may be there. Such a click is
    /// let go, and the preview brought up to date at once, so that what is
    /// clicked next is what is there.
    pub fn toggle_task(
        &mut self,
        marker: std::ops::Range<usize>,
        checked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = self.text(cx);
        if text != self.previewed {
            self.refresh(cx);
            return false;
        }
        // The preview says where the `[ ]` is in what it shows.
        let start = self.preview_spacing.source_offset(marker.start);
        let marker = start..start + marker.len();
        if !matches!(text.get(marker.clone()), Some("[ ]" | "[x]" | "[X]")) {
            return false;
        }
        let selection = self.editor.read(cx).selected_range();
        self.apply_edit(
            TextEdit {
                range: marker,
                replacement: if checked { "[x]" } else { "[ ]" }.to_string(),
                selection,
            },
            window,
            cx,
        );
        true
    }

    /// Moves the caret to a byte offset and scrolls it into view.
    pub fn reveal_offset(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            let position = editor.text().offset_to_position(offset);
            editor.set_cursor_position(position, window, cx);
            editor.focus(window, cx);
        });
    }

    /// Writes the text to `path`, or to the document's own path, off the main
    /// thread. The document is marked saved only once the write succeeded.
    ///
    /// With a `path` the document moves there, at once as far as later
    /// saves are concerned: they are written to the same file, after this
    /// one. If the move fails, the document stays where it was.
    pub fn save(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) -> Task<Result<()>> {
        let moving = path.is_some();
        let Some(path) = path.or_else(|| self.save_target().map(Path::to_path_buf)) else {
            return Task::ready(Err(anyhow::anyhow!("文档还没有保存位置")));
        };
        if moving {
            self.moving_to = Some(path.clone());
        }
        let text = self.editor.read(cx).value();
        // The settings are found on this thread; see `settings::use_file`.
        let line_ending = match Settings::load().line_endings {
            LineEndings::Keep => self.line_ending,
            LineEndings::Lf => LineEnding::Lf,
        };
        let (written, this_write) = oneshot::channel();
        let earlier_write = self.last_write.replace(this_write);
        self.writing += 1;
        let write = cx.background_spawn({
            let (path, text) = (path.clone(), text.clone());
            async move {
                if let Some(earlier_write) = earlier_write {
                    // Over, or given up: either way it is out of the way.
                    _ = earlier_write.await;
                }
                let result = write_atomically(&path, line_ending.written(&text).as_bytes());
                // What the file is like now is this document's doing.
                let stamp = DiskStamp::of(&path);
                drop(written);
                result.map(|()| stamp)
            }
        });
        cx.spawn(async move |this, cx| {
            let written = write.await;
            this.update(cx, |this, cx| {
                this.writing -= 1;
                // The move is over, whichever way it went, unless a later
                // one has taken its place.
                if moving && this.moving_to.as_ref() == Some(&path) {
                    this.moving_to = None;
                }
                this.disk = written?;
                this.gone = None;
                this.line_ending = line_ending;
                this.path = Some(path);
                // Typing may have continued while the file was being written.
                this.is_dirty = this.editor.read(cx).value() != text;
                this.saved_text = text;
                cx.emit(DocumentEvent::Saved);
                cx.notify();
                Ok(())
            })?
        })
    }
}

/// What the `number`th document never saved is called: 未命名1.md.
pub fn untitled_name(number: usize) -> String {
    format!("未命名{number}.md")
}

/// The least number from one whose untitled name is none of `taken`, the
/// titles of the other open documents.
pub fn free_untitled_number<'a>(taken: impl IntoIterator<Item = &'a str>) -> usize {
    let taken: Vec<&str> = taken.into_iter().collect();
    (1..)
        .find(|number| !taken.contains(&untitled_name(*number).as_str()))
        .expect("some number is free")
}

/// Reads a Markdown file as UTF-8. Other encodings are refused rather than
/// decoded lossily, which would corrupt the file on the next save.
pub fn read_markdown_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("无法读取 {}", path.display()))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| anyhow::anyhow!("{} 不是 UTF-8 编码的文本", path.display()))?;
    // A byte order mark is not part of the text.
    Ok(text
        .strip_prefix('\u{feff}')
        .map(str::to_string)
        .unwrap_or(text))
}

/// Tells the temporary files of this process's writes apart.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// Writes through a temporary sibling file, so a failed write never leaves a
/// truncated document behind.
///
/// Each write has a temporary file of its own. Two writes to one file at the
/// same time each put a whole text in its place, and the later one stays;
/// with one name between them, one would rename the other's half-written
/// file, or find its own already gone.
fn write_atomically(path: &Path, contents: &[u8]) -> Result<()> {
    let file_name = path
        .file_name()
        .with_context(|| format!("{} 不是有效的文件路径", path.display()))?;
    let mut temp_name = std::ffi::OsString::from(".");
    temp_name.push(file_name);
    temp_name.push(format!(
        ".{}-{}.tmp",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let temp_path = path.with_file_name(temp_name);

    let result = std::fs::write(&temp_path, contents).and_then(|()| {
        if let Ok(metadata) = std::fs::metadata(path) {
            // Keep the permissions of the file being replaced.
            _ = std::fs::set_permissions(&temp_path, metadata.permissions());
        }
        std::fs::rename(&temp_path, path)
    });
    if result.is_err() {
        _ = std::fs::remove_file(&temp_path);
    }
    result.with_context(|| format!("无法保存 {}", path.display()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn documents_never_saved_take_the_least_free_number() {
        assert_eq!(free_untitled_number([]), 1);
        assert_eq!(free_untitled_number(["未命名1.md", "a.md"]), 2);
        // A number given up by a closed one is taken again.
        assert_eq!(free_untitled_number(["未命名2.md"]), 1);
        // A saved file that happens to be called so counts too.
        assert_eq!(free_untitled_number(["未命名1.md", "未命名2.md"]), 3);
        assert_eq!(untitled_name(3), "未命名3.md");
    }

    // `super::*` also carries GPUI's `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fasttext-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn write_replaces_the_file_and_leaves_no_temporary_behind() {
        let dir = temp_dir("write");
        let path = dir.join("note.md");
        std::fs::write(&path, "old").unwrap();

        write_atomically(&path, "新内容".as_bytes()).unwrap();

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "新内容");
        let entries: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(entries.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn writes_at_the_same_time_all_succeed_and_leave_one_whole_file() {
        let dir = temp_dir("write-together");
        let path = dir.join("note.md");
        std::fs::write(&path, "old").unwrap();

        // Each holds one letter many times over, so that a file put together
        // from two of them would show.
        let texts: Vec<String> = (b'a'..=b't')
            .map(|letter| String::from(letter as char).repeat(64 * 1024))
            .collect();
        let results: Vec<Result<()>> = std::thread::scope(|scope| {
            let writers: Vec<_> = texts
                .iter()
                .map(|text| scope.spawn(|| write_atomically(&path, text.as_bytes())))
                .collect();
            writers
                .into_iter()
                .map(|writer| writer.join().unwrap())
                .collect()
        });

        let failed: Vec<_> = results
            .iter()
            .filter_map(|result| result.as_ref().err())
            .collect();
        assert!(
            failed.is_empty(),
            "{} of 20 failed: {failed:?}",
            failed.len()
        );
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(
            texts.contains(&written),
            "the file is not one of the texts written"
        );
        let entries: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(entries.len(), 1, "temporary files were left behind");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn read_strips_the_byte_order_mark_and_refuses_other_encodings() {
        let dir = temp_dir("read");
        let utf8 = dir.join("utf8.md");
        std::fs::write(&utf8, "\u{feff}# 标题").unwrap();
        assert_eq!(read_markdown_file(&utf8).unwrap(), "# 标题");

        let gbk = dir.join("gbk.md");
        std::fs::write(&gbk, [0xD6, 0xD0, 0xCE, 0xC4]).unwrap();
        assert!(read_markdown_file(&gbk).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
