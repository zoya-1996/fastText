//! The general settings: what the app opens with, how files are listed and
//! written, and what it remembers from one run to the next.

use super::*;

impl Workspace {
    /// How the app starts and saves, whatever is open in it.
    pub(super) fn render_general_page(&self, cx: &mut Context<Self>) -> Div {
        let named_folder = self.startup_folder().map(Path::to_path_buf);
        let starting = self
            .card(cx)
            .child(
                row(
                    "打开上次的文档",
                    Some("上次开着的文档原样回来，没保存的修改和还没起名字的草稿也在"),
                    cx,
                )
                .child(
                    Switch::new("restore-documents")
                        .checked(self.restores_documents())
                        .on_click(cx.listener(|this, restore: &bool, _, cx| {
                            this.set_restore_documents(*restore, cx);
                        })),
                ),
            )
            .child(
                row(
                    "启动时的文件夹",
                    Some("侧边栏里先显示哪个文件夹：上次用的那个、固定的一个，或者不显示"),
                    cx,
                )
                .child(
                    choices(cx)
                        .id("startup-folder")
                        .child(
                            chip(
                                "startup-folder-last",
                                "上次的",
                                named_folder.is_none() && self.restores_folder(),
                                cx,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_restore_folder(true, cx);
                            })),
                        )
                        .child(
                            chip("startup-folder-named", "指定的", named_folder.is_some(), cx)
                                // Which one is asked at once: there is
                                // nothing to start with until it is said.
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.startup_folder().is_none() {
                                        this.choose_startup_folder(window, cx);
                                    }
                                })),
                        )
                        .child(
                            chip(
                                "startup-folder-none",
                                "不打开",
                                named_folder.is_none() && !self.restores_folder(),
                                cx,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_restore_folder(false, cx);
                            })),
                        ),
                ),
            )
            .when_some(named_folder, |card, folder| {
                let about = if folder.is_dir() {
                    abbreviate_home(&folder.to_string_lossy())
                } else {
                    format!(
                        "{}（找不到这个文件夹，启动时不会打开）",
                        abbreviate_home(&folder.to_string_lossy())
                    )
                };
                card.child(
                    div().id("startup-folder-path").test_support().child(
                        described_row("指定的文件夹", Some(about.into()), cx).child(soft(
                            Button::new("choose-startup-folder")
                                .label("更换…")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.choose_startup_folder(window, cx);
                                })),
                            cx,
                        )),
                    ),
                )
            });

        // What the files of the folder are listed by in the sidebar.
        let order = self.file_order();
        let sort = |id: &'static str, label: &'static str, by: FileSort| {
            chip(id, label, order.by == by, cx).on_click(cx.listener(move |this, _, _, cx| {
                let order = this.file_order();
                this.set_file_order(FileOrder { by, ..order }, cx);
            }))
        };
        // The two ends are called by what is between them.
        let (forward, backward) = match order.by {
            FileSort::Name => ("A → Z", "Z → A"),
            FileSort::Modified | FileSort::Created => ("从旧到新", "从新到旧"),
        };
        let direction = |id: &'static str, label: &'static str, reversed: bool| {
            chip(id, label, order.reversed == reversed, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    let order = this.file_order();
                    this.set_file_order(FileOrder { reversed, ..order }, cx);
                },
            ))
        };
        let listing = self
            .card(cx)
            .child(
                row(
                    "排序方式",
                    Some("侧边栏里文件夹的文件按什么排；子文件夹总在文件前面，按名称排"),
                    cx,
                )
                .child(
                    choices(cx)
                        .id("file-sort")
                        .child(sort("file-sort-name", "名称", FileSort::Name))
                        .child(sort("file-sort-modified", "修改时间", FileSort::Modified))
                        .child(sort("file-sort-created", "创建时间", FileSort::Created)),
                ),
            )
            .child(
                row("排序顺序", None, cx).child(
                    choices(cx)
                        .id("file-sort-direction")
                        .child(direction("file-sort-forward", forward, false))
                        .child(direction("file-sort-backward", backward, true)),
                ),
            );
        let line_endings = self.line_endings();
        let ending = |id: &'static str, label: &'static str, this: LineEndings| {
            chip(id, label, line_endings == this, cx).on_click(cx.listener(
                move |workspace, _, _, cx| {
                    workspace.set_line_endings(this, cx);
                },
            ))
        };
        let saving = self
            .card(cx)
            .child(
                row(
                    "自动保存",
                    Some("停下来两秒后写进文件；还没有存过的新文档不会自动保存"),
                    cx,
                )
                .child(
                    Switch::new("auto-save")
                        .checked(self.auto_saves())
                        .on_click(cx.listener(|this, saves: &bool, window, cx| {
                            this.set_auto_save(*saves, window, cx);
                        })),
                ),
            )
            .child(
                row(
                    "别处改了文件就载入",
                    Some("同步盘或别的软件改了打开着的文件时，换成新内容；这里有没保存的修改时总会先问"),
                    cx,
                )
                .child(
                    Switch::new("reload-changed-files")
                        .checked(self.reloads_changed_files())
                        .on_click(cx.listener(|this, reload: &bool, _, cx| {
                            this.set_reload_changed_files(*reload, cx);
                        })),
                ),
            )
            .child(
                row(
                    "换行符",
                    Some("Windows 上写的文件常用 CRLF；保持原样时原来是什么就写回什么"),
                    cx,
                )
                .child(
                    choices(cx)
                        .id("line-endings")
                        .child(ending("line-endings-keep", "保持原样", LineEndings::Keep))
                        .child(ending("line-endings-lf", "统一为 LF", LineEndings::Lf)),
                ),
            );
        groups()
            .child(group(Some("启动"), starting, cx))
            .child(group(Some("文件列表"), listing, cx))
            .child(group(Some("保存"), saving, cx))
    }
}
