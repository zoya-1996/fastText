//! Pictures put into the document: chosen from a panel, dropped on the
//! window, or pasted.
//!
//! Whichever way one arrives, the same is done with it, as the settings
//! say: it is left where it is, a copy of it is kept beside the document or
//! in one folder for all, or it is handed to a command that puts it online.
//! The document then gets a link to where it ended up. The files are read
//! and written, and the command run, off the main thread.

use std::path::{Path, PathBuf};

use gpui_kit::component::{
    WindowExt as _,
    input::{InputEvent, InputState, Paste},
    notification::Notification,
};
use gpui_kit::*;

use super::Workspace;
use crate::{
    document::Document,
    markdown, pictures,
    settings::{ImagePlacement, Settings},
};

/// A picture to put into the document, as it arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picture {
    /// A file: chosen, dropped, or copied in the file manager.
    File(PathBuf),
    /// The picture itself, from the clipboard, with the end of the name a
    /// file of it would have.
    Pasted {
        bytes: Vec<u8>,
        extension: &'static str,
    },
    /// The picture itself, fetched from elsewhere (a document in Feishu),
    /// with the name its file is to have.
    Fetched { bytes: Vec<u8>, name: String },
}

/// What the settings say is done with pictures, and the fields of the
/// settings that say it.
pub(super) struct Pictures {
    pub placement: ImagePlacement,
    /// The folder beside a document its pictures are copied to.
    pub folder_name: Entity<InputState>,
    /// The one folder for all documents, if the user chose one.
    pub folder: Option<PathBuf>,
    /// The command that puts a picture online.
    pub upload_command: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl Pictures {
    pub fn new(settings: &Settings, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let folder_name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(pictures::DEFAULT_FOLDER_NAME)
                .default_value(settings.image_folder_name.clone())
        });
        let upload_command = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("picgo upload")
                .default_value(settings.image_upload_command.clone())
        });
        let _subscriptions = vec![
            cx.subscribe_in(&folder_name, window, Workspace::on_picture_field_event),
            cx.subscribe_in(&upload_command, window, Workspace::on_picture_field_event),
        ];
        Self {
            placement: settings.image_placement,
            folder_name,
            folder: settings.image_folder.clone(),
            upload_command,
            _subscriptions,
        }
    }
}

/// A picture as it ended up: what the document calls it, and what went
/// wrong on the way, if something did and it was left where it was.
pub(super) struct Placed {
    pub title: String,
    pub address: String,
    pub trouble: Option<String>,
}

/// What is done with a picture, read from the settings on the main thread
/// for the work off it.
#[derive(Clone)]
pub(super) struct Plan {
    placement: ImagePlacement,
    document: Option<PathBuf>,
    folder_name: String,
    folder: Option<PathBuf>,
    upload_command: String,
}

impl Plan {
    /// Does with `picture` what the settings say. Run off the main thread.
    pub(super) fn place(&self, picture: Picture) -> Placed {
        // What came without a file is given one first: in the folder the
        // settings name, or where there is none, in the usual one.
        let (bytes, name) = match picture {
            Picture::File(file) => return self.place_file(Ok(file), false),
            Picture::Pasted { bytes, extension } => (bytes, pasted_name(extension)),
            Picture::Fetched { bytes, name } => (bytes, name),
        };
        let folder = self.folder().or_else(pictures::default_folder);
        let kept = match folder {
            Some(folder) => pictures::keep_bytes(&bytes, &name, &folder)
                .map_err(|error| format!("图片没有存下来：{error}")),
            None => Err("没有地方存放这张图片".to_string()),
        };
        self.place_file(kept, true)
    }

    /// Does with the picture in `file` what the settings say; with
    /// `pasted`, a file just made for a picture that came without one.
    fn place_file(&self, file: Result<PathBuf, String>, pasted: bool) -> Placed {
        let document = self.document.as_deref();
        let file = match file {
            Ok(file) => file,
            Err(trouble) => {
                return Placed {
                    title: String::new(),
                    address: String::new(),
                    trouble: Some(trouble),
                };
            }
        };
        let title = pictures::title_of(&file);
        let here = |file: &Path, trouble: Option<String>| Placed {
            title: title.clone(),
            address: pictures::link_to(file, document),
            trouble,
        };
        if self.placement == ImagePlacement::Upload {
            return match pictures::upload(&self.upload_command, &file) {
                Ok(address) => Placed {
                    title,
                    address,
                    trouble: None,
                },
                // The document still gets the picture, from where it is.
                Err(error) => here(&file, Some(format!("{error:#}"))),
            };
        }
        match self.folder() {
            // A pasted picture was put there already.
            Some(_) if pasted => here(&file, None),
            Some(folder) => match pictures::keep_copy(&file, &folder) {
                Ok(copy) => here(&copy, None),
                Err(error) => here(&file, Some(format!("图片没有复制过去：{error}"))),
            },
            None => here(&file, None),
        }
    }

    /// Keeps a file that came with a document from Feishu (a video, say),
    /// and answers what the document calls it. It goes where pictures go,
    /// but is never handed to the command that uploads them: where the
    /// settings keep pictures where they are, or upload them, it goes to
    /// the folder beside the document, or where it has none, the usual one.
    pub(super) fn keep_file(&self, bytes: &[u8], name: &str) -> Result<String, String> {
        let folder = self
            .folder()
            .or_else(|| {
                pictures::folder_for(
                    ImagePlacement::BesideDocument,
                    self.document.as_deref(),
                    &self.folder_name,
                    None,
                )
            })
            .or_else(pictures::default_folder)
            .ok_or_else(|| "没有地方存放这个文件".to_string())?;
        let file = pictures::keep_bytes(bytes, name, &folder)
            .map_err(|error| format!("文件没有存下来：{error}"))?;
        Ok(pictures::link_to(&file, self.document.as_deref()))
    }

    fn folder(&self) -> Option<PathBuf> {
        pictures::folder_for(
            self.placement,
            self.document.as_deref(),
            &self.folder_name,
            self.folder.as_deref(),
        )
    }
}

/// The name a pasted picture is kept under: when it was pasted, to the
/// second, which tells one from the next.
fn pasted_name(extension: &str) -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or_default();
    format!("pasted-{seconds}.{extension}")
}

/// The end of the name a file of a picture in `format` has, for the kinds
/// the views show.
fn extension_of(format: ImageFormat) -> Option<&'static str> {
    match format {
        ImageFormat::Png => Some("png"),
        ImageFormat::Jpeg => Some("jpg"),
        ImageFormat::Webp => Some("webp"),
        ImageFormat::Gif => Some("gif"),
        ImageFormat::Svg => Some("svg"),
        ImageFormat::Bmp => Some("bmp"),
        _ => None,
    }
}

impl Workspace {
    /// What is done with a picture put into a document.
    pub fn image_placement(&self) -> ImagePlacement {
        self.pictures.placement
    }

    pub fn set_image_placement(&mut self, placement: ImagePlacement, cx: &mut Context<Self>) {
        // The field of the choice being left goes out of sight with it,
        // and is not left the way a field is: what it holds counts now.
        self.commit_picture_fields(cx);
        self.pictures.placement = placement;
        Settings {
            image_placement: placement,
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// The one folder pictures are copied to for all documents: the one
    /// chosen, or the usual one.
    pub fn image_folder(&self) -> Option<PathBuf> {
        self.pictures
            .folder
            .clone()
            .or_else(pictures::default_folder)
    }

    /// Chooses that folder, or with `None` goes back to the usual one.
    pub fn set_image_folder(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        self.pictures.folder = folder.clone();
        Settings {
            image_folder: folder,
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    pub(super) fn choose_image_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("存到这里".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(folder) = paths.await??.and_then(|paths| paths.into_iter().next()) {
                this.update(cx, |this, cx| this.set_image_folder(Some(folder), cx))?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    /// Names the folder beside a document its pictures are copied to.
    pub fn set_image_folder_name(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = name.to_string();
        self.pictures
            .folder_name
            .update(cx, |field, cx| field.set_value(name, window, cx));
        self.commit_picture_fields(cx);
    }

    /// Sets the command that puts a picture online.
    pub fn set_image_upload_command(
        &mut self,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = command.to_string();
        self.pictures
            .upload_command
            .update(cx, |field, cx| field.set_value(command, window, cx));
        self.commit_picture_fields(cx);
    }

    /// Takes over what the fields of the settings hold.
    pub(super) fn commit_picture_fields(&mut self, cx: &mut Context<Self>) {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_string();
        let (image_folder_name, image_upload_command) = (
            value(&self.pictures.folder_name),
            value(&self.pictures.upload_command),
        );
        let settings = Settings::load();
        if settings.image_folder_name != image_folder_name
            || settings.image_upload_command != image_upload_command
        {
            Settings {
                image_folder_name,
                image_upload_command,
                ..settings
            }
            .save();
        }
        cx.notify();
    }

    fn on_picture_field_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Typing writes no file; leaving a field does, and so does Return.
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
            self.commit_picture_fields(cx);
        }
    }

    /// Whether the views fetch pictures that are on the network.
    pub fn shows_remote_images(&self) -> bool {
        self.remote_images
    }

    pub fn set_remote_images(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.remote_images = shown;
        Settings {
            remote_images: shown,
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// The file the link or picture at the caret leads to, if it leads to
    /// one on this machine: from the folder of the document where the link
    /// says so. Whether the file is there is not looked at.
    pub fn linked_file_at_caret(&self, cx: &App) -> Option<PathBuf> {
        let (text, caret) = match self.view_mode {
            // As the source has it: the block that is open may show a
            // link without its address.
            super::ViewMode::Live => self.active_live().read(cx).written_at_caret(cx),
            super::ViewMode::Editor | super::ViewMode::Split => {
                let editor = self.active_document().read(cx).editor().read(cx);
                Some((editor.value().to_string(), editor.cursor()))
            }
            super::ViewMode::Preview => None,
        }?;
        let address = markdown::link_target_at(&text, caret)?;
        crate::preview::local_path(&address, self.active_document().read(cx).base_dir())
    }

    /// Opens that file with what the system opens such files with, or with
    /// `reveal` shows it where the system keeps files.
    pub(super) fn open_linked_file(
        &mut self,
        reveal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.linked_file_at_caret(cx) else {
            return;
        };
        if !file.exists() {
            window.push_notification(
                Notification::warning(format!("找不到这个文件：{}", file.display())),
                cx,
            );
            return;
        }
        if reveal {
            super::reveal_in_file_manager(&file, cx);
        } else {
            cx.open_with_system(&file);
        }
    }

    /// Asks for pictures to put into the document, from a panel.
    pub(super) fn choose_pictures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("插入".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = paths.await??.unwrap_or_default();
            let chosen: Vec<_> = chosen.into_iter().map(Picture::File).collect();
            if !chosen.is_empty() {
                this.update_in(cx, |this, window, cx| {
                    this.insert_pictures(chosen, window, cx);
                })?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    /// What was dropped on the window: pictures go into the document, and
    /// everything else is opened, as files and folders are.
    pub fn take_dropped(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (dropped, others): (Vec<_>, Vec<_>) = paths
            .into_iter()
            .partition(|path| path.is_file() && pictures::is_picture(path));
        self.open_paths(others, window, cx);
        if !dropped.is_empty() {
            let dropped = dropped.into_iter().map(Picture::File).collect();
            self.insert_pictures(dropped, window, cx);
        }
    }

    /// Pasting, before the editor has it: files copied in the file manager
    /// and a picture on the clipboard go into the document as what they
    /// are. Anything else is the editor's to paste.
    pub(super) fn on_paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if self.typing_outside_the_document(window, cx) {
            return;
        }
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let (mut files, mut pasted, mut has_text) = (Vec::new(), Vec::new(), false);
        for entry in item.entries() {
            match entry {
                ClipboardEntry::String(_) => has_text = true,
                ClipboardEntry::Image(image) => {
                    if let Some(extension) = extension_of(image.format) {
                        pasted.push(Picture::Pasted {
                            bytes: image.bytes.clone(),
                            extension,
                        });
                    }
                }
                ClipboardEntry::ExternalPaths(paths) => files.extend(paths.paths().iter().cloned()),
            }
        }
        // Files come with their names as text, for editors that can paste
        // nothing else. Here it is the files that were copied: pasted as
        // their names they would be words that lead nowhere.
        if !files.is_empty() {
            cx.stop_propagation();
            self.take_pasted_files(files, window, cx);
            return;
        }
        // Text is what the editor pastes; a picture that came with it, as
        // from a page of a browser, is beside the point.
        if has_text || pasted.is_empty() {
            return;
        }
        cx.stop_propagation();
        self.insert_pictures(pasted, window, cx);
    }

    /// Files pasted into the document: pictures as pictures, and any other
    /// file as a link to it.
    fn take_pasted_files(
        &mut self,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (shown, linked): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|file| file.is_file() && pictures::is_picture(file));
        if !linked.is_empty() {
            let document = self
                .active_document()
                .read(cx)
                .path()
                .map(Path::to_path_buf);
            let links = linked
                .iter()
                .map(|file| {
                    let name = file
                        .file_name()
                        .map(|name| name.to_string_lossy().replace(['[', ']'], ""))
                        .unwrap_or_default();
                    format!("[{name}]({})", pictures::link_to(file, document.as_deref()))
                })
                .collect::<Vec<_>>()
                .join("\n\n");
            self.format(window, cx, |text, selection| {
                let selection = selection.start.min(text.len())..selection.end.min(text.len());
                let end = selection.start + links.len();
                markdown::TextEdit {
                    range: selection,
                    replacement: links,
                    selection: end..end,
                }
            });
        }
        if !shown.is_empty() {
            let shown = shown.into_iter().map(Picture::File).collect();
            self.insert_pictures(shown, window, cx);
        }
    }

    /// What is done with a picture put into `document`, as the settings
    /// say now.
    pub(super) fn picture_plan(&self, document: &Entity<Document>, cx: &App) -> Plan {
        self.picture_plan_at(document.read(cx).path().map(Path::to_path_buf), cx)
    }

    /// What the settings say is done with a picture put into the document
    /// of the file `document`, which may not be open, or not be yet.
    pub(super) fn picture_plan_at(&self, document: Option<PathBuf>, cx: &App) -> Plan {
        Plan {
            placement: self.pictures.placement,
            document,
            folder_name: self.pictures.folder_name.read(cx).value().to_string(),
            folder: self.pictures.folder.clone(),
            upload_command: self.pictures.upload_command.read(cx).value().to_string(),
        }
    }

    /// Puts `pictures` into the document where the caret is, each after
    /// what the settings say is done with it. What could not be done is
    /// said, and the picture then stays where it was.
    pub fn insert_pictures(
        &mut self,
        pictures: Vec<Picture>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.view_mode == super::ViewMode::Preview {
            window.push_notification(
                Notification::warning("预览里不能改动文档；换到即时渲染或源码再插入图片。"),
                cx,
            );
            return;
        }
        let plan = self.picture_plan(self.active_document(), cx);
        let document = self.active_document().downgrade();
        let placing = cx.background_spawn(async move {
            pictures
                .into_iter()
                .map(|picture| plan.place(picture))
                .collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let placed = placing.await;
            this.update_in(cx, |this, window, cx| {
                // The links belong to the document the pictures were put
                // into: one that was closed or left meanwhile gets none.
                if document.upgrade().as_ref() != Some(this.active_document()) {
                    return;
                }
                for trouble in placed.iter().filter_map(|placed| placed.trouble.as_ref()) {
                    window.push_notification(Notification::error(trouble.clone()), cx);
                }
                let links: Vec<_> = placed
                    .into_iter()
                    .filter(|placed| !placed.address.is_empty())
                    .map(|placed| (placed.title, placed.address))
                    .collect();
                if !links.is_empty() {
                    this.format(window, cx, |text, selection| {
                        markdown::insert_pictures(text, selection, &links)
                    });
                }
            })
        })
        .detach_and_log_err(cx);
    }

    /// Throws away the file of the picture selected in the live view, and
    /// takes the picture out of the document with it.
    ///
    /// Taking a picture out of a document leaves its file alone: undoing
    /// has to bring the picture back, and another document may show the
    /// same file. So the file goes only when that is asked for, here, and
    /// goes to the trash, from where it can be had back. A copy this app
    /// made is thrown away at once; a file that is the user's own, which
    /// the document only points to, is asked about first.
    pub fn trash_selected_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live = self.active_live().clone();
        let selected = {
            let live = live.read(cx);
            live.selected_picture()
                .zip(live.selected_picture_block().cloned())
        };
        let Some((at, picture)) = selected else {
            return;
        };
        let (file, document, text) = {
            let document = self.active_document().read(cx);
            (
                crate::preview::local_path(&picture.address, document.base_dir()),
                document.path().map(Path::to_path_buf),
                document.text(cx),
            )
        };
        let Some(file) = file else {
            window.push_notification(
                Notification::info("这张图片在网上，这台电脑上没有它的文件。"),
                cx,
            );
            return;
        };
        if !file.is_file() {
            window.push_notification(
                Notification::warning(format!("找不到这个文件：{}", file.display())),
                cx,
            );
            return;
        }
        // Shown a second time in this document, the file is still needed.
        if text.matches(picture.address.as_str()).count() > 1 {
            window.push_notification(
                Notification::info("文档里别处还用着这张图片，文件没有动。"),
                cx,
            );
            return;
        }
        let name = pictures::title_of(&file);
        let is_a_copy = pictures::is_a_copy(
            &file,
            document.as_deref(),
            &self.pictures.folder_name.read(cx).value(),
            self.pictures.folder.as_deref(),
        );
        let asked = (!is_a_copy).then(|| {
            window.prompt(
                PromptLevel::Warning,
                &format!("把“{name}”移到{}？", pictures::TRASH_NAME),
                Some(&format!(
                    "它不是复制到文档旁的那一份，而是文件本身：\n{}",
                    file.display()
                )),
                &[&format!("移到{}", pictures::TRASH_NAME), "取消"],
                cx,
            )
        });
        let trash = pictures::Trash::now();
        cx.spawn_in(window, async move |this, cx| {
            if let Some(asked) = asked
                && !asked.await.is_ok_and(|answer| answer == 0)
            {
                return Ok(());
            }
            let thrown = cx.background_spawn(async move { trash.take(&file) }).await;
            this.update_in(cx, |_, window, cx| match thrown {
                Ok(()) => {
                    // The picture goes with its file, where it is still the
                    // one that was meant.
                    live.update(cx, |live, cx| {
                        let still_selected = live.selected_picture() == Some(at)
                            && live
                                .selected_picture_block()
                                .is_some_and(|now| now.address == picture.address);
                        if still_selected {
                            live.delete_selected_picture(window, cx);
                        }
                    });
                    window.push_notification(
                        Notification::info(format!("“{name}”已移到{}。", pictures::TRASH_NAME)),
                        cx,
                    );
                }
                Err(error) => window.push_notification(
                    Notification::error(format!("没能移到{}：{error:#}", pictures::TRASH_NAME)),
                    cx,
                ),
            })
        })
        .detach_and_log_err(cx);
    }
}
