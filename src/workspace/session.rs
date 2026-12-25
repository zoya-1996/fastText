//! What was open when the app was last used: which documents, and what in
//! them was not saved.
//!
//! It is kept in a file of its own beside the settings, since it holds text
//! of the user's and the settings are a few lines to be read at a glance.
//! The file is written a moment after anything about the open documents
//! changes, and when the window is asked to close; a crash loses at most
//! that moment. When the app starts, the documents come back as they were:
//! a file with its unsaved changes still unsaved, and a document that never
//! had a file as the draft it was.

use std::path::PathBuf;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use serde::{Deserialize, Serialize};

use super::Workspace;
use crate::{document::read_markdown_file, settings::Settings};

const FILE_NAME: &str = "session.json";

/// How long after a change the open documents are written down.
const REMEMBER_AFTER: std::time::Duration = std::time::Duration::from_secs(1);

/// How long the window waits, as it is made, for the files of what was
/// open last time: read in that time, they are in its first frame. A
/// drive that answers takes a fraction of this.
const BACK_AT_ONCE: std::time::Duration = std::time::Duration::from_millis(100);

/// The longest the window shows nothing while files that took longer are
/// read: after this it shows what it has.
const COMES_BACK_WITHIN: std::time::Duration = std::time::Duration::from_millis(400);

/// A document that was open.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Remembered {
    /// Its file, if it had one.
    path: Option<PathBuf>,
    /// Its text, where that was not what its file held: unsaved changes,
    /// or all of a document that never had a file.
    draft: Option<String>,
    /// Whether it was opened in the sidebar's folder and not by itself.
    /// Not said in a file written before this was kept: then it goes by
    /// where the file is.
    of_folder: Option<bool>,
    /// Whether it had no tab: a file of the sidebar's list that was put
    /// away. It comes back to the list, and is opened when it is wanted.
    shelved: bool,
    /// What a document put away without a file was called.
    name: Option<String>,
    /// Where it stood in the list of files.
    place: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Session {
    documents: Vec<Remembered>,
    /// Which of them was showing.
    active: usize,
}

impl Session {
    fn file() -> Option<PathBuf> {
        Some(Settings::directory()?.join(FILE_NAME))
    }

    fn load() -> Self {
        Self::file()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    /// Writes it down, or with nothing to remember clears what was.
    fn save(&self, file: &std::path::Path) {
        if self.documents.is_empty() {
            _ = std::fs::remove_file(file);
            return;
        }
        if let Some(directory) = file.parent() {
            _ = std::fs::create_dir_all(directory);
        }
        if let Ok(json) = serde_json::to_string(self) {
            _ = std::fs::write(file, json);
        }
    }
}

impl Workspace {
    /// Whether the documents open when the app was last used are opened
    /// again when it starts.
    pub fn restores_documents(&self) -> bool {
        self.restore_documents
    }

    pub fn set_restore_documents(&mut self, restore: bool, cx: &mut Context<Self>) {
        self.restore_documents = restore;
        Settings {
            restore_documents: restore,
            ..Settings::load()
        }
        .save();
        // Switched off, what was written down is of no use, and holds text
        // the user may not want kept.
        self.remember_session(cx);
        cx.notify();
    }

    /// What is open now, as it is written down.
    fn session(&self, cx: &App) -> Session {
        let mut session = Session::default();
        if !self.restore_documents {
            return session;
        }
        for (ix, open) in self.documents.iter().enumerate() {
            let document = open.document.read(cx);
            // An untitled document nothing was written in is nothing.
            if document.is_pristine() {
                continue;
            }
            if ix == self.active {
                session.active = session.documents.len();
            }
            let unsaved = document.is_dirty() || document.path().is_none();
            session.documents.push(Remembered {
                path: document.path().map(|path| path.to_path_buf()),
                draft: unsaved.then(|| document.text(cx).to_string()),
                of_folder: Some(open.of_folder),
                shelved: false,
                // What one never saved is called, which the ones put away
                // are numbered around.
                name: document
                    .path()
                    .is_none()
                    .then(|| document.title().to_string()),
                place: Some(open.place),
            });
        }
        session.documents.extend(self.shelved_remembered());
        session
    }

    /// The files of the list that have no tab, as they are written down:
    /// after the open ones, which the one showing is counted among.
    fn shelved_remembered(&self) -> impl Iterator<Item = Remembered> + '_ {
        self.shelf.iter().map(|shelved| Remembered {
            path: shelved.path.clone(),
            draft: shelved.draft.clone(),
            of_folder: Some(false),
            shelved: true,
            name: Some(shelved.name.to_string()),
            place: Some(shelved.place),
        })
    }

    /// Writes down what is open, now. Done where there may be no later:
    /// when the window is asked to close.
    pub fn remember_session(&mut self, cx: &mut Context<Self>) {
        self.remembering = None;
        if let Some(file) = Session::file() {
            self.session(cx).save(&file);
        }
    }

    /// Writes down what is open once it has stayed as it is for a moment,
    /// off the main thread.
    pub(super) fn remember_session_soon(&mut self, cx: &mut Context<Self>) {
        // The window is closing, and what it leaves was written down.
        if self.session_sealed {
            return;
        }
        let Some(file) = Session::file() else {
            return;
        };
        let rest = cx.background_executor().timer(REMEMBER_AFTER);
        self.remembering = Some(cx.spawn(async move |this, cx| {
            rest.await;
            let Ok(session) = this.update(cx, |this, cx| this.session(cx)) else {
                return;
            };
            cx.background_spawn(async move { session.save(&file) })
                .await;
        }));
    }

    /// Opens again what was open when the app was last used, where that
    /// was asked for. The files are read off the main thread, and the
    /// documents come in the order they had.
    ///
    /// They are waited for here, for [`BACK_AT_ONCE`] at most, so that the
    /// first frame the window draws has them. A window starts on an empty
    /// document, ready to be written in, and files that are a few
    /// thousand letters are read in less than a frame takes: read only
    /// after that frame, they came into a window that had shown the empty
    /// document first, its name in the title bar and its line open with
    /// "开始写作…" on it, and the whole page flashed at every start (the
    /// user saw it once they were starting the app again and again).
    /// Files that take longer, on a drive that is slow to answer or to be
    /// fetched by the system first, come when they are read, and until
    /// then the window shows nothing: see [`Self::wait_for_documents`].
    pub(super) fn restore_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.restore_documents {
            return;
        }
        let session = Session::load();
        if session.documents.is_empty() {
            return;
        }
        let read = cx.background_spawn(async move {
            // A file that was put away is not read: that it is there still
            // is all that is asked of it.
            let texts: Vec<_> = session
                .documents
                .iter()
                .map(|remembered| {
                    let path = remembered.path.as_deref()?;
                    if remembered.shelved {
                        path.exists().then(String::new)
                    } else {
                        read_markdown_file(path).ok()
                    }
                })
                .collect();
            (session, texts)
        });
        match cx
            .foreground_executor()
            .block_with_timeout(BACK_AT_ONCE, read)
        {
            Ok((session, texts)) => self.bring_back(session, texts, window, cx),
            Err(read) => {
                self.wait_for_documents(window, cx);
                cx.spawn_in(window, async move |this, cx| {
                    let (session, texts) = read.await;
                    this.update_in(cx, |this, window, cx| {
                        this.bring_back(session, texts, window, cx)
                    })
                })
                .detach_and_log_err(cx);
            }
        }
    }

    /// Opens the documents of `session`, whose files were read as `texts`
    /// says, each in its place.
    fn bring_back(
        &mut self,
        session: Session,
        texts: Vec<Option<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = self;
        // Whatever of it comes back, the wait is over.
        this.documents_are_here(cx);
        {
            {
                // What the user opened meanwhile is what they want to see.
                let untouched =
                    this.documents.len() == 1 && this.active_document().read(cx).is_pristine();
                let mut showing = None;
                for (ix, (remembered, on_disk)) in
                    session.documents.into_iter().zip(texts).enumerate()
                {
                    let Remembered {
                        path,
                        draft,
                        of_folder,
                        shelved,
                        name,
                        place,
                    } = remembered;
                    // The list goes on from where it was.
                    if let Some(place) = place {
                        this.next_place = this.next_place.max(place);
                    }
                    if shelved {
                        let there = path.is_some() && on_disk.is_some();
                        // Its file is gone, or there was nothing to it.
                        if !there && (path.is_some() || draft.is_none()) {
                            continue;
                        }
                        let name = name
                            .or_else(|| {
                                let name = path.as_deref()?.file_name()?;
                                Some(name.to_string_lossy().into_owned())
                            })
                            .unwrap_or_else(|| "未命名".to_string());
                        let place = place.unwrap_or_else(|| this.take_place());
                        this.shelf.push(super::shelf::Shelved {
                            place,
                            draft: draft.filter(|_| path.is_none()),
                            path,
                            name: name.into(),
                        });
                        cx.notify();
                        continue;
                    }
                    match (path.zip(on_disk), draft) {
                        // The file is there: it opens, and what was not
                        // saved in it is in it again, not saved.
                        (Some((path, text)), draft) => {
                            // The folder is in the sidebar already.
                            let of_folder = !this.sidebar.folders.is_empty()
                                && of_folder.unwrap_or_else(|| {
                                    this.sidebar.folder_holding(&path).is_some()
                                });
                            this.add_document_from(Some(path), text, of_folder, window, cx);
                            if let Some(draft) = draft {
                                this.restore_draft(draft, window, cx);
                            }
                            this.stand_at(place);
                        }
                        // It never had a file, or its file is gone: what
                        // there was of it comes back without one.
                        (None, Some(draft)) => {
                            this.add_document(None, String::new(), window, cx);
                            this.restore_draft(draft, window, cx);
                            this.stand_at(place);
                            // Called what it was called, where that is
                            // known and no other is called so by now.
                            if let Some(name) = name.filter(|name| {
                                this.listed_files(cx)
                                    .iter()
                                    .filter(|(listed, _)| listed.as_ref() == name.as_str())
                                    .count()
                                    == 0
                            }) {
                                let document = this.active_document().clone();
                                document.update(cx, |document, _| document.set_untitled_name(name));
                                this.update_window_title(window, cx);
                            }
                        }
                        // A file that is gone, with nothing unsaved in it.
                        (None, None) => continue,
                    }
                    if ix == session.active {
                        showing = Some(this.active_document().clone());
                    }
                }
                if untouched
                    && let Some(ix) = showing.and_then(|document| this.position_of(&document))
                {
                    this.activate(ix, window, cx);
                }
            }
        }
    }

    /// Has the window show nothing until the documents it starts with are
    /// here: [`Self::documents_are_here`] says when.
    ///
    /// A window starts on an empty document, ready to be written in, and
    /// the files are read off the main thread, which takes a frame or a
    /// few. Until then that empty document was what showed, its name in
    /// the title bar and its line open with "开始写作…" on it, and then the
    /// documents that were open took its place: the whole page flashed at
    /// every start (the user saw it once they were starting the app again
    /// and again). The window's own ground is all there is to see for
    /// those frames instead, see [`Self::veil`].
    pub fn wait_for_documents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.coming_back = true;
        self.veil(window, cx);
    }

    /// Lays the window's own ground over all of it until the documents it
    /// is waiting for are here ([`Self::unveil_when_ready`]): what shows
    /// until then would be the empty document it started on.
    ///
    /// Not for longer than [`COMES_BACK_WITHIN`]: a file kept on a drive
    /// that is slow to answer, or one the system has to fetch first, is
    /// no reason for a window that shows nothing.
    pub(super) fn veil(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.veiled = true;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(COMES_BACK_WITHIN).await;
            this.update(cx, |this, cx| {
                this.coming_back = false;
                if std::mem::take(&mut this.veiled) {
                    cx.notify();
                }
            })
        })
        .detach_and_log_err(cx);
    }

    /// The documents the window was waiting for are here, or will not
    /// come.
    pub(super) fn documents_are_here(&mut self, cx: &mut Context<Self>) {
        self.coming_back = false;
        self.unveil_when_ready(cx);
    }

    /// Shows the window, once the documents it was waiting for are here.
    pub(super) fn unveil_when_ready(&mut self, cx: &mut Context<Self>) {
        if self.veiled && !self.coming_back {
            self.veiled = false;
            cx.notify();
        }
    }

    /// Whether the window is starting, and shows nothing yet.
    pub fn shows_nothing_yet(&self) -> bool {
        self.veiled
    }

    /// What lies over the window until then: its own ground, and nothing
    /// on it to press.
    pub(super) fn render_wait(&self, cx: &App) -> Option<AnyElement> {
        self.veiled.then(|| {
            div()
                .id("startup-cover")
                .test_support()
                .absolute()
                .inset_0()
                .bg(cx.theme().background)
                .occlude()
                .into_any_element()
        })
    }

    /// Gives the document showing, which was just opened again, the place
    /// it had in the list of files.
    fn stand_at(&mut self, place: Option<u64>) {
        if let (Some(place), Some(open)) = (place, self.documents.get_mut(self.active)) {
            open.place = place;
        }
    }

    /// Makes `draft` the text of the document showing, as changes that are
    /// not saved.
    pub(super) fn restore_draft(
        &mut self,
        draft: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document().clone();
        document.update(cx, |document, cx| {
            document.restore_draft(&draft, window, cx)
        });
    }

    /// Writes down which documents were open as the window closes, after
    /// the user said what becomes of each unsaved one: `open` are the ones
    /// that were open before they were asked, `showing` the one in front.
    ///
    /// No drafts of the open documents are kept here. What was saved is
    /// in its file; what the user chose not to save is not brought back
    /// against their word. A document that still has no file was let go,
    /// and is left out. The files put away in the sidebar's list are
    /// written down as they are, the ones never saved with their text:
    /// they were not asked about, and are in the list when the app comes
    /// back.
    pub(super) fn seal_session(
        &mut self,
        open: &[Entity<crate::document::Document>],
        showing: &Entity<crate::document::Document>,
        cx: &mut Context<Self>,
    ) {
        self.remembering = None;
        self.session_sealed = true;
        let Some(file) = Session::file() else {
            return;
        };
        let mut session = Session::default();
        if self.restore_documents {
            for document in open {
                let Some(path) = document.read(cx).path().map(|path| path.to_path_buf()) else {
                    continue;
                };
                if document == showing {
                    session.active = session.documents.len();
                }
                let place = self
                    .position_of(document)
                    .map(|ix| self.documents[ix].place);
                session.documents.push(Remembered {
                    path: Some(path),
                    draft: None,
                    of_folder: Some(self.is_of_folder(document)),
                    shelved: false,
                    name: None,
                    place,
                });
            }
            session.documents.extend(self.shelved_remembered());
        }
        session.save(&file);
    }
}
