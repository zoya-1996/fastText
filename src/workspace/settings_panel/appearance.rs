//! How the window looks: the theme, the block being edited, the wallpaper,
//! the type and the measure of the page, and what shows while the app
//! starts.

use super::*;

impl Workspace {
    /// How text is set: its sizes, how wide the page grows, and whether
    /// How text is set: its sizes, how wide the page is, and whether the
    /// lines of the source are numbered. Part of what the window looks like.
    fn text_card(&self, cx: &mut Context<Self>) -> Div {
        let (source, rendered) = self.font_sizes();
        let limits = crate::workspace::FONT_SIZE_RANGE;
        // A size is a number to be set exactly, a step at a time: a slider
        // would have it guessed at.
        let stepper = |id: &'static str, size: f32, set: fn(&mut Self, f32, &mut Context<Self>)| {
            let step = |id: String, icon: IconName, by: f32, at_end: bool| {
                Button::new(ElementId::Name(id.into()))
                    .ghost()
                    .small()
                    .icon(icon)
                    .disabled(at_end)
                    .on_click(cx.listener(move |this, _, _, cx| set(this, size + by, cx)))
            };
            // A number is something set, like what is in a field, and
            // stands out of the card as a field does.
            choices(cx)
                .bg(raised_color(cx))
                .id(id)
                .child(step(
                    format!("{id}-smaller"),
                    IconName::Minus,
                    -1.,
                    size <= *limits.start(),
                ))
                .child(div().w(px(36.)).text_center().child(format!("{size:.0}")))
                .child(step(
                    format!("{id}-larger"),
                    IconName::Plus,
                    1.,
                    size >= *limits.end(),
                ))
        };
        let page_width = self.page_width();
        let width_button = |id: &'static str, label: &'static str, width: PageWidth| {
            chip(id, label, page_width == width, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.set_page_width(width, cx)))
        };
        let body_font = self.body_font();
        let font_button = |id: &'static str, label: &'static str, font: BodyFont| {
            chip(id, label, body_font == font, cx).on_click(
                cx.listener(move |this, _, window, cx| this.set_body_font(font, window, cx)),
            )
        };
        let line_spacing = self.line_spacing();
        let spacing_button = |id: &'static str, label: &'static str, spacing: LineSpacing| {
            chip(id, label, line_spacing == spacing, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.set_line_spacing(spacing, cx)))
        };
        let font_hint = if self.body_font_is_found() {
            "即时渲染和预览里文字的字体；代码仍然用等宽字体"
        } else if body_font == BodyFont::Custom && self.body_font_family().is_empty() {
            "在右边选一种这台电脑上装着的字体"
        } else {
            "这台电脑上没有这种字体，文字仍然用默认的"
        };
        // The two sizes are one setting to the eye, and share a row: each
        // number with the name of what it is the size of before it.
        let muted = cx.theme().muted_foreground;
        let named = |name: &'static str, stepper: Stateful<Div>| {
            h_flex()
                .gap_2()
                .child(div().text_xs().text_color(muted).child(name))
                .child(stepper)
        };
        self.card(cx)
            .child(
                row("字号", Some("⌘+ 和 ⌘− 把两种一起调大调小"), cx).child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_4()
                        .child(named(
                            "正文",
                            stepper("body-font-size", rendered, |this, size, cx| {
                                let (source, _) = this.font_sizes();
                                this.set_font_sizes(source, size, cx);
                            }),
                        ))
                        .child(named(
                            "源码",
                            stepper("source-font-size", source, |this, size, cx| {
                                let (_, rendered) = this.font_sizes();
                                this.set_font_sizes(size, rendered, cx);
                            }),
                        )),
                ),
            )
            .child(
                row("正文字体", Some(font_hint), cx).child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_3()
                        .child(
                            choices(cx)
                                .id("body-font")
                                .child(font_button("body-font-default", "默认", BodyFont::Default))
                                .child(font_button("body-font-serif", "衬线", BodyFont::Serif))
                                .child(font_button("body-font-custom", "自选", BodyFont::Custom)),
                        )
                        .when_some(self.body_font_picker().cloned(), |this, picker| {
                            this.child(
                                div()
                                    .id("body-font-family")
                                    .test_support()
                                    .w(px(180.))
                                    .child(
                                        Select::new(&picker)
                                            .small()
                                            .placeholder("选一种字体")
                                            .search_placeholder("搜索字体"),
                                    ),
                            )
                        }),
                ),
            )
            .child(
                row("行距", Some("行与行、段与段之间留多少"), cx).child(
                    choices(cx)
                        .id("line-spacing")
                        .child(spacing_button(
                            "line-spacing-compact",
                            "紧凑",
                            LineSpacing::Compact,
                        ))
                        .child(spacing_button(
                            "line-spacing-regular",
                            "适中",
                            LineSpacing::Regular,
                        ))
                        .child(spacing_button(
                            "line-spacing-loose",
                            "宽松",
                            LineSpacing::Loose,
                        )),
                ),
            )
            .child(
                row("页面宽度", Some("一行最多排多宽；窗口比它窄时跟着窗口"), cx).child(
                    choices(cx)
                        .id("page-width")
                        .child(width_button("page-width-narrow", "窄", PageWidth::Narrow))
                        .child(width_button("page-width-medium", "适中", PageWidth::Medium))
                        .child(width_button("page-width-wide", "宽", PageWidth::Wide))
                        .child(width_button("page-width-full", "撑满", PageWidth::Full)),
                ),
            )
            .child(
                row("行号", Some("源码视图左边标出每一行是第几行"), cx).child(
                    Switch::new("line-numbers")
                        .checked(self.line_numbers())
                        .on_click(cx.listener(|this, shown: &bool, window, cx| {
                            this.set_line_numbers(*shown, window, cx);
                        })),
                ),
            )
    }

    /// The theme, and how the block being edited is set off.
    pub(super) fn render_appearance_page(&self, cx: &mut Context<Self>) -> Div {
        // The file is a few hundred bytes, and read only while the
        // settings show; the shortcut and the menu change the theme too.
        let appearance = Settings::load().appearance;
        let appearance_button = |id: &'static str, label: &'static str, choice: Appearance| {
            chip(id, label, appearance == choice, cx)
                .on_click(move |_, _, cx| crate::theme::set_appearance(choice, cx))
        };
        // A color of the user's own stands in for the style, so none of
        // them is the one showing while there is one.
        let has_color = self.editing_background(cx).is_some();
        let block_style = self.block_style;
        let style_button = |id: &'static str, label: &'static str, style: BlockStyle| {
            chip(id, label, !has_color && block_style == style, cx).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.set_block_style(style, window, cx);
                },
            ))
        };
        let theme = self.card(cx).child(
            row("主题", Some("⇧⌘D 在浅色和深色之间来回切"), cx).child(
                choices(cx)
                    .id("appearance")
                    .child(appearance_button(
                        "appearance-system",
                        "跟随系统",
                        Appearance::System,
                    ))
                    .child(appearance_button(
                        "appearance-light",
                        "浅色",
                        Appearance::Light,
                    ))
                    .child(appearance_button(
                        "appearance-dark",
                        "深色",
                        Appearance::Dark,
                    )),
            ),
        );
        // A color of the user's own is one more of the styles, and sits at
        // the end of them.
        let block = self.card(cx).child(
            row(
                "底板",
                Some(if has_color {
                    "正在用自选的颜色；点任一样式换回去"
                } else {
                    "即时渲染里垫在这一块后面；关闭就只显示光标。最右边的色块是自选颜色"
                }),
                cx,
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_3()
                    .child(
                        choices(cx)
                            .id("block-style")
                            .child(style_button(
                                "block-style-rainbow",
                                "彩虹",
                                BlockStyle::Rainbow,
                            ))
                            .child(style_button(
                                "block-style-starry",
                                "星空",
                                BlockStyle::Starry,
                            ))
                            .child(style_button("block-style-plain", "素色", BlockStyle::Plain))
                            .child(style_button("block-style-off", "关闭", BlockStyle::Off)),
                    )
                    .child(
                        ColorPicker::new(&self.editing_background)
                            .small()
                            .anchor(Anchor::TopRight)
                            .featured_colors(editing_background_presets()),
                    ),
            ),
        );
        let preview = Button::new("preview-startup-animation")
            .xsmall()
            .ghost()
            .icon(IconName::Play)
            .label("预览")
            .on_click(cx.listener(|this, _, window, cx| {
                this.preview_startup_animation(window, cx);
            }));
        // What is looked for first comes first: the theme, the wallpaper
        // and the block being edited are what the window looks like at a
        // glance, and are seen without scrolling.
        groups()
            .child(group(Some("主题"), theme, cx))
            .child(group(Some("壁纸"), self.wallpaper_card(cx), cx))
            .child(group(Some("正在编辑的块"), block, cx))
            .child(group(Some("文字与页面"), self.text_card(cx), cx))
            // What was set is seen at once, without starting the app again.
            .child(headed_group(
                "启动动画",
                preview.into_any_element(),
                self.startup_card(cx),
                cx,
            ))
    }

    /// The picture behind the window, and how strongly it shows.
    fn wallpaper_card(&self, cx: &mut Context<Self>) -> Div {
        let picture = self.editing_image.clone();
        let has_wallpaper = picture.is_some();
        self.card(cx)
            .child(
                picture_row(
                    thumbnail(picture, None, cx),
                    if has_wallpaper {
                        "已设置"
                    } else {
                        "没有壁纸"
                    },
                    "图片、动图，或 H.264 视频（mp4、mov），整张显示",
                    cx,
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_2()
                        .when(has_wallpaper, |this| {
                            this.child(
                                Button::new("remove-wallpaper")
                                    .ghost()
                                    .small()
                                    .label("移除")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_editing_image(None, cx);
                                    })),
                            )
                        })
                        .child(soft(
                            Button::new("choose-editing-image")
                                .small()
                                .label(if has_wallpaper {
                                    "换一个…"
                                } else {
                                    "选择文件…"
                                })
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(ChooseEditingImage), cx);
                                }),
                            cx,
                        )),
                ),
            )
            // How strongly the wallpaper shows is the user's to weigh
            // against how easily the text over it reads.
            .when(has_wallpaper, |this| {
                this.child(
                    row("浓度", Some("往右更清楚，往左文字更好读"), cx).child(
                        div()
                            .id("wallpaper-strength")
                            .flex_shrink_0()
                            .w(SLIDER_WIDTH)
                            .child(Slider::new(&self.wallpaper_strength)),
                    ),
                )
            })
    }

    /// The startup animation: whether it plays, for how long, and what.
    fn startup_card(&self, cx: &mut Context<Self>) -> Div {
        let picture = self.startup_image.clone();
        let has_picture = picture.is_some();
        let seconds = self.startup_seconds(cx);
        let playing = self
            .card(cx)
            .child(
                row(
                    "打开软件时播放",
                    Some("窗口在动画下面照常准备；按任意键或点一下跳过"),
                    cx,
                )
                .child(
                    Switch::new("startup-animation")
                        .checked(self.startup_animation)
                        .on_click(cx.listener(|this, plays: &bool, _, cx| {
                            this.set_startup_animation(*plays, cx);
                        })),
                ),
            )
            .child(
                row("展示时长", None, cx).child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_3()
                        .child(format_seconds(seconds))
                        .child(
                            div()
                                .id("startup-seconds")
                                .w(SLIDER_WIDTH)
                                .child(Slider::new(&self.startup_seconds)),
                        ),
                ),
            );
        playing.child(
            picture_row(
                thumbnail(picture, Some(sky::backdrop(cx)), cx),
                if has_picture {
                    "自选画面"
                } else {
                    "自带 · 星空"
                },
                "可以换成自己的图片、动图，或 H.264 视频（mp4、mov）",
                cx,
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .when(has_picture, |this| {
                        this.child(
                            Button::new("remove-startup-image")
                                .ghost()
                                .small()
                                .label("恢复默认")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_startup_image(None, cx);
                                })),
                        )
                    })
                    .child(soft(
                        Button::new("choose-startup-image")
                            .small()
                            .label(if has_picture {
                                "换一个…"
                            } else {
                                "选择文件…"
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.choose_startup_image(window, cx);
                            })),
                        cx,
                    )),
            ),
        )
    }
}

/// A row that begins with a small picture of what is set.
fn picture_row(
    thumbnail: impl IntoElement,
    title: &'static str,
    about: &'static str,
    cx: &App,
) -> Div {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .min_h(ROW_HEIGHT)
        .py_2()
        .gap_4()
        .justify_between()
        .child(
            h_flex().flex_1().min_w_0().gap_3().child(thumbnail).child(
                v_flex()
                    .min_w_0()
                    .gap_0p5()
                    .child(title)
                    .child(div().text_xs().text_color(muted).child(about)),
            ),
        )
}

/// A small picture of `picture`. Without one it shows `sky`, the sky the
/// app plays by itself, or with neither an empty frame.
fn thumbnail(picture: Option<Arc<Path>>, sky: Option<Background>, cx: &App) -> Div {
    let theme = cx.theme();
    let frame = div()
        .relative()
        .flex_shrink_0()
        .w(THUMBNAIL.0)
        .h(THUMBNAIL.1)
        .rounded(theme.radius + px(2.))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();
    match (picture, sky) {
        // A video is shown by its still: small, it need not move.
        (Some(picture), _) => frame.child(
            img(crate::backdrop::still_path(&picture))
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded(theme.radius + px(2.))
                .object_fit(ObjectFit::Cover),
        ),
        (None, Some(sky)) => frame.bg(sky).child(sky::star_field(None, 1., cx)).child(
            Icon::new(IconName::Sparkle)
                .size(px(18.))
                .text_color(theme.yellow),
        ),
        (None, None) => frame.bg(theme.background).child(
            Icon::new(IconName::Image)
                .size(px(18.))
                .text_color(theme.muted_foreground),
        ),
    }
}

/// A length of time as the settings say it: whole seconds without a
/// fraction, half ones with it.
fn format_seconds(seconds: f32) -> String {
    if seconds.fract().abs() < 0.05 {
        format!("{seconds:.0} 秒")
    } else {
        format!("{seconds:.1} 秒")
    }
}

/// Backgrounds offered first for the block being edited: soft tints, light
/// enough to sit behind text in either theme.
fn editing_background_presets() -> Vec<Hsla> {
    [
        0x3b82f62e, 0x06b6d42e, 0x22c55e2e, 0xeab3082e, 0xf973162e, 0xef44442e, 0xa855f72e,
        0xec48992e,
    ]
    .into_iter()
    .map(|color| rgba(color).into())
    .collect()
}
