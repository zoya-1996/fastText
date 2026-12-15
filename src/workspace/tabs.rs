//! Closing several documents at once, and the menu that offers it: on a
//! tab, and on a document in the sidebar's list of the open ones.

use gpui_kit::*;

use super::{Leave, Workspace};
use crate::{
    actions::{
        CloseDocuments, Closing, DocumentItems, RenameDocument, RevealInFinder, RevealPath,
        closing_menu,
    },
    document::Document,
};

impl Workspace {
    /// The documents `which` closes, counted from `about`, in the order of
    /// their tabs.
    pub fn documents_to_close(
        &self,
        which: Closing,
        about: &Entity<Document>,
        cx: &App,
    ) -> Vec<Entity<Document>> {
        // An untouched document alone in the window is what closing
        // everything leaves: there is nothing in it to close.
        if let [only] = self.documents.as_slice()
            && only.document.read(cx).is_pristine()
        {
            return Vec::new();
        }
        let place = self.position_of(about);
        self.documents
            .iter()
            .enumerate()
            .filter(|(ix, open)| match which {
                Closing::This => open.document == *about,
                Closing::Others => open.document != *about,
                Closing::ToTheRight => place.is_some_and(|place| *ix > place),
                Closing::Saved => !open.document.read(cx).is_dirty(),
                Closing::All => true,
            })
            .map(|(_, open)| open.document.clone())
            .collect()
    }

    /// The ways of closing the menu of `about` offers, each with whether
    /// there is anything for it to close.
    pub fn closing_offered(&self, about: &Entity<Document>, cx: &App) -> Vec<(Closing, bool)> {
        [
            Closing::This,
            Closing::Others,
            Closing::ToTheRight,
            Closing::Saved,
            Closing::All,
        ]
        .into_iter()
        .map(|which| (which, !self.documents_to_close(which, about, cx).is_empty()))
        .collect()
    }

    /// Closes the documents `which` names, counted from `about`. The ones
    /// with nothing to lose go at once; the others are asked about one by
    /// one, and the first the user means to keep stops the rest from being
    /// closed.
    pub fn close_documents(
        &mut self,
        which: Closing,
        about: &Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The window is on its way out, and is asking about each already.
        if self.settling {
            return;
        }
        let closing = self.documents_to_close(which, about, cx);
        // What the window goes on showing: what it showed, or with that
        // closed the document the command was about.
        let stay_on = [self.active_document().clone(), about.clone()];
        self.close_set(closing, Leave::Tab, stay_on, window, cx);
    }

    /// Closes `closing`, and then shows the first of `stay_on` that is
    /// open still. See [`Self::close_documents`].
    pub(super) fn close_set(
        &mut self,
        closing: Vec<Entity<Document>>,
        leave: Leave,
        stay_on: [Entity<Document>; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settling {
            return;
        }
        let (unsaved, saved): (Vec<_>, Vec<_>) = closing
            .into_iter()
            .partition(|document| document.read(cx).is_dirty());
        for document in &saved {
            self.remove_document(document, leave, window, cx);
        }
        if unsaved.is_empty() {
            self.show_first_open(&stay_on, window, cx);
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            for document in unsaved {
                let closed = this
                    .update_in(cx, |this, window, cx| {
                        // Closed meanwhile by other means: nothing to ask.
                        if this.position_of(&document).is_none() {
                            return Task::ready(Ok(true));
                        }
                        this.close_document(document, leave, window, cx)
                    })?
                    .await?;
                if !closed {
                    // Kept, and showing: the question was about it. The
                    // ones not asked about yet are kept with it.
                    return anyhow::Ok(());
                }
            }
            this.update_in(cx, |this, window, cx| {
                this.show_first_open(&stay_on, window, cx);
            })
        })
        .detach_and_log_err(cx);
    }

    /// Shows the first of `documents` that is open still.
    fn show_first_open(
        &mut self,
        documents: &[Entity<Document>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = documents
            .iter()
            .find_map(|document| self.position_of(document));
        if let Some(ix) = open
            && ix != self.active
        {
            self.activate(ix, window, cx);
        }
    }

    pub(super) fn on_close_documents(
        &mut self,
        action: &CloseDocuments,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let about = match action.about {
            Some(id) => self
                .documents
                .iter()
                .map(|open| &open.document)
                .find(|document| document.entity_id().as_u64() == id)
                .cloned(),
            None => Some(self.active_document().clone()),
        };
        // Closed since its menu came up: there is nothing to count from.
        let Some(about) = about else {
            return;
        };
        self.close_documents(action.which, &about, window, cx);
    }

    /// Brings up the menu of `about` at `position`: the ways to close it,
    /// and the others counted from it.
    pub(super) fn show_closing_menu(
        &mut self,
        about: &Entity<Document>,
        in_list: bool,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offered = self.closing_offered(about, cx);
        let id = about.entity_id().as_u64();
        let showing = about == self.active_document();
        let rename: Box<dyn Action> = if showing && !in_list {
            Box::new(RenameDocument::ACTIVE)
        } else {
            Box::new(RenameDocument {
                about: Some(id),
                in_list,
            })
        };
        let reveal = about.read(cx).path().map(|path| -> Box<dyn Action> {
            if showing {
                Box::new(RevealInFinder)
            } else {
                Box::new(RevealPath {
                    path: path.to_path_buf(),
                })
            }
        });
        let own = DocumentItems { rename, reveal };
        closing_menu(Some(id), &offered, Some(own)).show(position, window, cx);
    }

    /// Brings up, at `position`, the ways of closing that are about no one
    /// document: the saved ones, and all of them.
    pub(super) fn show_close_all_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offered: Vec<_> = self
            .closing_offered(&self.active_document().clone(), cx)
            .into_iter()
            .filter(|(which, _)| matches!(which, Closing::Saved | Closing::All))
            .collect();
        closing_menu(None, &offered, None).show(position, window, cx);
    }
}
