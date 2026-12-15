//! Renaming the file of an open document, in place: the name on its tab or
//! on its row in the sidebar's list of open documents becomes a field.

use std::path::{Path, PathBuf};

use gpui_kit::component::{
    Sizable as _,
    input::{Escape, Input, InputEvent, InputState},
};
use gpui_kit::*;

use super::{SidebarTab, Workspace, report_error, same_file};
use crate::{actions::RenameDocument, document::Document};

/// Where the field for a new name stands: on the document's tab, or on its
/// row in the list of open documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RenamePlace {
    Tab,
    Row,
}

/// A document whose file is being given a new name.
pub(super) struct Renaming {
    pub document: Entity<Document>,
    pub place: RenamePlace,
    pub input: Entity<InputState>,
    _subscription: Subscription,
}

impl Workspace {
    pub(super) fn on_rename_document(
        &mut self,
        action: &RenameDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = match action.about {
            Some(id) => self
                .documents
                .iter()
                .map(|open| &open.document)
                .find(|document| document.entity_id().as_u64() == id)
                .cloned(),
            None => Some(self.active_document().clone()),
        };
        // Closed since its menu came up.
        let Some(document) = document else {
            return;
        };
        // On its tab while there are tabs, which there are not for one
        // document alone; then on its row, which is brought into sight.
        // A document of the folder has no row in the list of files opened
        // one by one: its field is on its tab, which is shown for it even
        // where one document alone would have none.
        let listed = !self.is_of_folder(&document);
        let place = if listed && (action.in_list || self.documents.len() < 2) {
            RenamePlace::Row
        } else {
            RenamePlace::Tab
        };
        if place == RenamePlace::Row
            && document.read(cx).path().is_some()
            && !(self.sidebar.visible && self.sidebar.tab == SidebarTab::OpenDocuments)
        {
            self.sidebar.visible = true;
            self.sidebar.tab = SidebarTab::OpenDocuments;
            self.save_settings();
        }
        self.start_renaming(document, place, window, cx);
    }

    /// The field a new name is typed in, where the name of the document
    /// being renamed stood.
    pub(super) fn render_rename_field(
        &self,
        input: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("rename-field")
            .test_support()
            .flex_1()
            .min_w(px(120.))
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                this.cancel_renaming(window, cx);
            }))
            .child(Input::new(input).xsmall())
            .into_any_element()
    }

    /// Asks for a new name for `document`'s file, at `place`. A document
    /// never saved has no file to rename: naming it is saving it, so the
    /// panel that asks where to save comes up instead.
    pub(super) fn start_renaming(
        &mut self,
        document: Entity<Document>,
        place: RenamePlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = document.read(cx).path().map(Path::to_path_buf) else {
            self.save_document(document, true, window, cx)
                .detach_and_log_err(cx);
            return;
        };
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        // The name is chosen without what follows its last dot, as the
        // system's file manager does: that part is kept unless typed over.
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().len())
            .unwrap_or(name.len());
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        input.update(cx, |input, cx| {
            input.set_selected_range(0..stem, cx);
            input.focus(window, cx);
        });
        let _subscription = cx.subscribe_in(&input, window, Self::on_renaming_input);
        self.renaming = Some(Renaming {
            document,
            place,
            input,
            _subscription,
        });
        cx.notify();
    }

    fn on_renaming_input(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::PressEnter { .. } => self.finish_renaming(window, cx),
            // Clicking away keeps what was typed, as the file manager does.
            InputEvent::Blur => self.finish_renaming(window, cx),
            InputEvent::Change | InputEvent::Focus => {}
        }
    }

    /// Puts the field away and leaves the name as it was.
    pub(super) fn cancel_renaming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.take().is_some() {
            self.focus_active_pane(window, cx);
            cx.notify();
        }
    }

    /// Gives the file the name typed, in the folder it is in. A name that
    /// cannot be taken is said why, and the file keeps its own.
    fn finish_renaming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else {
            return;
        };
        cx.notify();
        let typed = renaming.input.read(cx).value().to_string();
        let document = renaming.document;
        let (old, writing) = {
            let document = document.read(cx);
            (
                document.path().map(Path::to_path_buf),
                document.is_writing(),
            )
        };
        let Some(old) = old else {
            return;
        };
        let new = match renamed_path(&old, &typed) {
            Ok(Some(new)) => new,
            Ok(None) => return self.focus_active_pane(window, cx),
            Err(problem) => {
                return report_error(&anyhow::anyhow!(problem), window, cx);
            }
        };
        if writing {
            return report_error(&anyhow::anyhow!("文件正在保存，保存完再改名"), window, cx);
        }
        self.focus_active_pane(window, cx);
        let moved = cx.background_spawn({
            let (old, new) = (old.clone(), new.clone());
            async move { rename_file(&old, &new) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let moved = moved.await;
            this.update_in(cx, |this, window, cx| match moved {
                Ok(()) => {
                    document.update(cx, |document, cx| document.moved_to(new.clone(), cx));
                    this.move_feishu_counterpart(&old, &new, cx);
                    cx.add_recent_document(&new);
                    this.sidebar.refresh(cx);
                    cx.notify();
                }
                Err(error) => report_error(&error, window, cx),
            })
        })
        .detach_and_log_err(cx);
    }
}

/// Moves `old` to `new`, unless something is there already: a rename never
/// writes over another file. One that differs only by case is the same file
/// on a system that does not tell case apart, and may be renamed to.
fn rename_file(old: &Path, new: &Path) -> anyhow::Result<()> {
    if new.exists() && !same_file(old, new) {
        let name = new
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        anyhow::bail!("这个文件夹里已经有“{name}”了，换个名字吧");
    }
    std::fs::rename(old, new).map_err(|error| anyhow::anyhow!("没能改名：{error}"))
}

/// Where `old` goes when it is renamed to what was `typed`, in the folder it
/// is in: `None` when the name is the same, so nothing is to be done. A name
/// typed with no extension keeps the file's own.
pub(super) fn renamed_path(old: &Path, typed: &str) -> Result<Option<PathBuf>, &'static str> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("名字不能是空的");
    }
    if typed.contains(['/', '\\', ':']) || typed.chars().any(char::is_control) {
        return Err("名字里不能有 / \\ : 这几个字符");
    }
    if typed == "." || typed == ".." {
        return Err("这个名字不能用");
    }
    let mut name = typed.to_string();
    if Path::new(typed).extension().is_none()
        && let Some(extension) = old.extension()
    {
        name.push('.');
        name.push_str(&extension.to_string_lossy());
    }
    let new = old.with_file_name(name);
    Ok((new != old).then_some(new))
}

#[cfg(test)]
mod tests {
    // `super::*` also carries GPUI's `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_new_name_stays_in_the_folder_and_keeps_the_extension_unless_given_one() {
        let old = Path::new("/notes/草稿.md");
        assert_eq!(
            renamed_path(old, "周报"),
            Ok(Some(PathBuf::from("/notes/周报.md")))
        );
        assert_eq!(
            renamed_path(old, "  周报.markdown "),
            Ok(Some(PathBuf::from("/notes/周报.markdown")))
        );
        // The same name is nothing to do.
        assert_eq!(renamed_path(old, "草稿"), Ok(None));
        assert_eq!(renamed_path(old, "草稿.md"), Ok(None));
        // A file with no extension gets none.
        assert_eq!(
            renamed_path(Path::new("/notes/README"), "说明"),
            Ok(Some(PathBuf::from("/notes/说明")))
        );
    }

    #[test]
    fn a_name_that_would_leave_the_folder_or_is_empty_is_refused() {
        let old = Path::new("/notes/a.md");
        for typed in ["", "   ", "../a", "x/y", "a:b", ".", ".."] {
            assert!(renamed_path(old, typed).is_err(), "{typed:?}");
        }
    }
}
