//! The settings of editing: the bar over a selection, and what becomes of
//! the pictures put into a document.

use super::*;

impl Workspace {
    /// How writing behaves, and what is done with the pictures put into a
    /// document: what shows over a selection, where a picture goes.
    pub(super) fn render_editor_page(&self, cx: &mut Context<Self>) -> Div {
        let editing = self.card(cx).child(
            row(
                "选中文字时的工具条",
                Some("这些操作都在右键菜单里。打开后，选中文字时还会在上方浮出一条：粗体、斜体、下划线、高亮等"),
                cx,
            )
            .child(
                Switch::new("selection-toolbar-switch")
                    .checked(self.shows_selection_toolbar())
                    .on_click(cx.listener(|this, shown: &bool, _, cx| {
                        this.set_selection_toolbar(*shown, cx);
                    })),
            ),
        );
        groups()
            .child(group(Some("文字"), editing, cx))
            .child(group(
                Some("插入图片时"),
                self.picture_placement_card(cx),
                cx,
            ))
            .child(group(Some("显示图片"), self.remote_pictures_card(cx), cx))
    }

    /// What is done with a picture put into a document: the choices, what
    /// the one in effect needs filled in, and what it comes to, a fact to
    /// a line.
    fn picture_placement_card(&self, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let placement = self.image_placement();
        let choice = |id: &'static str, label: &'static str, this: ImagePlacement| {
            chip(id, label, placement == this, cx).on_click(cx.listener(
                move |workspace, _, _, cx| {
                    workspace.set_image_placement(this, cx);
                },
            ))
        };
        // What a choice does is said a fact to a line, each named: where
        // the file goes, what the document reads, and what to know. One
        // long sentence holding all of it was not taken in.
        let ink = cx.theme().foreground.opacity(0.85);
        let mono = cx.theme().mono_font_family.clone();
        let well = cx.theme().background;
        let fact = |name: &'static str, what: SharedString| {
            h_flex()
                .items_start()
                .gap_3()
                .text_xs()
                .child(
                    div()
                        .flex_shrink_0()
                        .w(FACT_NAME_WIDTH)
                        .text_color(muted)
                        .child(name),
                )
                .child(div().flex_1().min_w_0().text_color(ink).child(what))
        };
        // What the document will read, as it will read it.
        let sample = pictures::sample_link(
            placement,
            &self.pictures.folder_name.read(cx).value(),
            self.pictures.folder.as_deref(),
        );
        let written = h_flex()
            .id("image-sample")
            .test_support()
            .items_start()
            .gap_3()
            .text_xs()
            .child(
                div()
                    .flex_shrink_0()
                    .w(FACT_NAME_WIDTH)
                    .text_color(muted)
                    .child("文档里写"),
            )
            .child(
                div()
                    .min_w_0()
                    .px_1p5()
                    .rounded(px(4.))
                    .bg(well)
                    .font_family(mono)
                    .text_color(ink)
                    .truncate()
                    .child(sample),
            );
        let named = |name: &'static str| div().text_sm().text_color(muted).child(name);
        // What the choice in effect needs filled in is under it, and what
        // the others need is out of the way.
        let (field, facts): (Option<Div>, Vec<Div>) = match placement {
            ImagePlacement::Keep => (
                None,
                vec![
                    fact("图片去哪", "不复制也不移动，还在它原来的地方".into()),
                    fact("要知道", "原图被移走或删掉，或者文档拿到别的电脑上，图片就显示不出来".into()),
                    fact("例外", "粘贴的截图本来没有文件，会存到“图片”文件夹里的 fastText 文件夹".into()),
                ],
            ),
            ImagePlacement::BesideDocument => (
                Some(
                    v_flex()
                        .gap_1p5()
                        .child(named("文件夹的名字"))
                        .child(field(
                            "image-folder-name",
                            Input::new(&self.pictures.folder_name),
                            cx,
                        )),
                ),
                vec![
                    fact("图片去哪", "复制到文档所在的文件夹里、叫这个名字的文件夹；没有就新建".into()),
                    fact("好处", "文档和这个文件夹一起搬走、发给别人，图片都还在".into()),
                    fact("例外", "还没保存过的文档没有“旁边”，图片先留在原处；保存之后再放进来的才会复制".into()),
                ],
            ),
            ImagePlacement::Folder => {
                let folder = self
                    .image_folder()
                    .map(|folder| folder.to_string_lossy().into_owned())
                    .unwrap_or_default();
                (
                    Some(
                        v_flex().gap_1p5().child(named("文件夹")).child(
                            h_flex()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .id("image-folder")
                                        .test_support()
                                        .flex_1()
                                        .min_w_0()
                                        .h(FIELD_HEIGHT)
                                        .px_2p5()
                                        .rounded(cx.theme().radius + px(2.))
                                        .bg(cx.theme().background)
                                        .child(div().truncate().child(folder)),
                                )
                                .when(self.pictures.folder.is_some(), |this| {
                                    this.child(
                                        Button::new("reset-image-folder")
                                            .ghost()
                                            .label("恢复默认")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_image_folder(None, cx);
                                            })),
                                    )
                                })
                                .child(soft(
                                    Button::new("choose-image-folder")
                                        .label("选择…")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.choose_image_folder(window, cx);
                                        })),
                                    cx,
                                )),
                        ),
                    ),
                    vec![
                        fact("图片去哪", "不管文档在哪，都复制到这一个文件夹".into()),
                        fact("要知道", "文档换地方不影响图片；拿到别的电脑上图片会显示不出来".into()),
                    ],
                )
            }
            ImagePlacement::Upload => (
                Some(
                    v_flex()
                        .gap_1p5()
                        .child(named("上传用的命令"))
                        .child(field(
                            "image-upload-command",
                            Input::new(&self.pictures.upload_command),
                            cx,
                        )),
                ),
                vec![
                    fact("图片去哪", "交给这条命令传到图床：命令后面会自动跟上图片的路径，它输出的最后一个网址写进文档".into()),
                    fact("怎么填", "PicGo 填 picgo upload；uPic 填它的程序路径加 -u。图床的账号在那个工具里配，fastText 不保存".into()),
                    fact("传不上去", "会有提示，文档里先写图片原来的位置".into()),
                ],
            ),
        };
        self.card(cx)
            .py_5()
            .gap_4()
            .child(v_flex().gap_1().child("图片文件放到哪里").child(
                div().text_xs().text_color(muted).child(
                    "拖进窗口的、粘贴的、用“格式 → 从文件插入图片…”选的图片，都按这里选的办",
                ),
            ))
            // As wide as its choices, not as the card.
            .child(
                h_flex().child(
                    choices(cx)
                        .id("image-placement")
                        .child(choice("image-keep", "保留原位置", ImagePlacement::Keep))
                        .child(choice(
                            "image-beside",
                            "复制到文档旁",
                            ImagePlacement::BesideDocument,
                        ))
                        .child(choice(
                            "image-folder-choice",
                            "复制到指定文件夹",
                            ImagePlacement::Folder,
                        ))
                        .child(choice("image-upload", "上传到图床", ImagePlacement::Upload)),
                ),
            )
            .children(field)
            // Where the file goes, then what the document reads for it,
            // then what to know.
            .child({
                let mut facts = facts.into_iter();
                v_flex()
                    .gap_1p5()
                    .children(facts.next())
                    .child(written)
                    .children(facts)
            })
    }

    /// Whether the pictures a document has from the network are shown.
    fn remote_pictures_card(&self, cx: &mut Context<Self>) -> Div {
        self.card(cx).child(
            row(
                "显示网上的图片",
                Some("文档里 http(s) 开头的图片；关掉就不联网去取"),
                cx,
            )
            .child(
                Switch::new("remote-images")
                    .checked(self.shows_remote_images())
                    .on_click(cx.listener(|this, shown: &bool, _, cx| {
                        this.set_remote_images(*shown, cx);
                    })),
            ),
        )
    }
}
