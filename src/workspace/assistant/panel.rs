//! Drawing the panel: its head, what it shows before the service is set
//! up or anything is asked, the turns of the conversation, and the field
//! a question is typed in.

use super::*;

impl Workspace {
    pub(in crate::workspace) fn render_assistant(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let set_up = self.ai_is_set_up();
        let model = self.assistant.config.model.clone();
        let muted = cx.theme().muted_foreground;
        let head_button = |id: &'static str, icon: IconName, hint: &'static str| {
            Button::new(id).ghost().xsmall().icon(icon).tooltip(hint)
        };

        v_flex()
            .id("assistant")
            .test_support()
            .size_full()
            .bg(self.chrome_surface(cx.theme().sidebar, cx))
            .text_color(cx.theme().sidebar_foreground)
            .child(
                pane_head()
                    .pl_3()
                    .pr_1p5()
                    .gap_1()
                    .child(pane_title("AI", cx).flex_shrink_0())
                    .child(
                        div()
                            .id("assistant-model")
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(model),
                    )
                    .child(
                        head_button("assistant-new", IconName::Plus, "新对话")
                            .disabled(self.assistant.turns.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.new_conversation(cx))),
                    )
                    .child(
                        head_button("assistant-settings", IconName::Settings, "模型设置").on_click(
                            cx.listener(|this, _, window, cx| this.show_ai_settings(window, cx)),
                        ),
                    )
                    .child(
                        head_button("assistant-close", IconName::Close, "收起（⌘J）").on_click(
                            cx.listener(|this, _, window, cx| this.toggle_assistant(window, cx)),
                        ),
                    ),
            )
            .child(div().flex_1().min_h_0().child(if !set_up {
                self.render_assistant_setup(cx)
            } else if self.assistant.turns.is_empty() {
                self.render_assistant_welcome(cx)
            } else {
                self.render_transcript(cx)
            }))
            .when(set_up, |this| this.child(self.render_composer(cx)))
    }

    /// What the panel shows while there is no service to ask.
    fn render_assistant_setup(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .id("assistant-setup")
            .test_support()
            .size_full()
            .items_center()
            .gap_3()
            .pt_10()
            .px_5()
            .child(div().text_sm().child("还没有设置模型"))
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .text_center()
                    .child("填上一个服务的地址、密钥和模型，就可以让它解释、总结、翻译文档，或者回答关于文档的问题。"),
            )
            .child(
                Button::new("assistant-set-up")
                    .small()
                    .label("去设置…")
                    .on_click(cx.listener(|this, _, window, cx| this.show_ai_settings(window, cx))),
            )
            .into_any_element()
    }

    /// What it shows before anything was asked.
    fn render_assistant_welcome(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .id("assistant-welcome")
            .test_support()
            .size_full()
            .gap_2()
            .pt_8()
            .px_5()
            .text_xs()
            .text_color(muted)
            .child("选中一段文字，再点下面的“解释”“总结”“翻译”，或者直接提问。")
            .child("什么都没选中时，说的是整篇文档。输入框上面写着会带上什么。")
            .child("内容发给你设置的那个服务；回答只显示在这里，不会改动文档。")
            .into_any_element()
    }

    fn render_transcript(&self, cx: &mut Context<Self>) -> AnyElement {
        let workspace = cx.weak_entity();
        MessageScroller::new(
            "assistant-transcript",
            self.assistant.scroller.clone(),
            move |ix, _, cx| {
                workspace
                    .update(cx, |this, cx| this.render_turn(ix, cx))
                    .unwrap_or_else(|_| div().into_any_element())
            },
        )
        .with_jump_button_label("回到最新")
        // The scroller sets its rows further apart than a narrow panel
        // has room for.
        .with_row_style(StyleRefinement::default().pb_4())
        .size_full()
        .into_any_element()
    }

    fn render_turn(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(turn) = self.assistant.turns.get(ix) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        // What is set off from the panel is in the page's color, as the
        // field at its foot is: the panel's own is the color the theme sets
        // code and bubbles off with elsewhere.
        let well = self.chrome_surface(theme.background, cx);
        let is_last = ix + 1 == self.assistant.turns.len();
        let message = match &turn.said {
            Said::Asked { request, about } => {
                Message::new().alignment(MessageAlignment::End).content(
                    MessageContent::new().bubble(
                        Bubble::new()
                            .alignment(MessageAlignment::End)
                            .with_variant(BubbleVariant::Secondary)
                            .content(
                                BubbleContent::new()
                                    .bg(well)
                                    .child(request.clone())
                                    .when_some(about.clone(), |this, about| {
                                        this.child(div().text_xs().text_color(muted).child(about))
                                    }),
                            ),
                    ),
                )
            }
            Said::Answered { view, answer } => {
                let waiting = match answer {
                    Answer::Waiting => Some("正在等回答…"),
                    Answer::Thinking => Some("正在思考…"),
                    _ => None,
                };
                let note = match answer {
                    Answer::Truncated => Some("回答到了服务允许的长度，被截断了。".to_string()),
                    Answer::Refused => Some("模型没有回答这个请求。".to_string()),
                    Answer::Stopped => Some("已停止。".to_string()),
                    _ => None,
                };
                let failure = match answer {
                    Answer::Failed(why) => Some(why.clone()),
                    _ => None,
                };
                let can_retry = is_last && !answer.is_under_way() && *answer != Answer::Complete;
                let text = turn.content.clone();
                let mut content = MessageContent::new();
                if !text.is_empty() {
                    content = content.bubble(
                        Bubble::new().with_variant(BubbleVariant::Ghost).child(
                            TextView::new(view)
                                .style(preview::text_view_style_over(ANSWER_FONT_SIZE, well, cx))
                                // Nothing an answer names is fetched: what a
                                // model writes for the address of a picture
                                // would be asked for the moment it is drawn.
                                // Its footnotes are drawn by views of their
                                // own, which are told the same.
                                .markdown_extensions(preview::markdown_extensions(
                                    preview::embedded_images(),
                                ))
                                .image_source({
                                    let images = preview::embedded_images();
                                    move |uri| images(uri)
                                })
                                .code_block_actions(|code_block, _, _| {
                                    Clipboard::new("copy").value(code_block.code()).xsmall()
                                })
                                .on_link_click(|url, event, _, cx| {
                                    if !event.is_right_click() {
                                        cx.open_url(url);
                                    }
                                })
                                .selectable(true)
                                .text_size(ANSWER_FONT_SIZE)
                                .line_height(relative(1.6)),
                        ),
                    );
                }
                if let Some(waiting) = waiting {
                    content = content.child(
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .text_color(muted)
                            .child(Spinner::new().xsmall())
                            .child(waiting),
                    );
                }
                if let Some(failure) = failure {
                    content = content.bubble(
                        Bubble::new()
                            .with_variant(BubbleVariant::Destructive)
                            .child(failure),
                    );
                }
                if let Some(note) = note {
                    content = content.child(div().text_xs().text_color(muted).child(note));
                }
                if *answer == Answer::Complete || can_retry {
                    content = content.child(
                        h_flex()
                            .gap_1()
                            .when(!text.is_empty(), |this| {
                                this.child(
                                    Clipboard::new(("assistant-copy", ix))
                                        .value(text)
                                        .tooltip("拷贝回答")
                                        .xsmall(),
                                )
                            })
                            .when(can_retry, |this| {
                                this.child(
                                    Button::new(("assistant-retry", ix))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::RefreshCw)
                                        .label("重试")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.retry_answer(window, cx);
                                        })),
                                )
                            }),
                    );
                }
                Message::new().content(content)
            }
        };
        message.into_any_element()
    }

    /// The field a question is typed into, with what it is about over it.
    fn render_composer(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, radius, field) = (theme.muted_foreground, theme.radius, theme.background);
        let answering = self.assistant.is_answering();
        let excerpt = self.assistant_excerpt(cx);
        let nothing_to_ask_about = excerpt.is_none();
        let attach = self.assistant.attach;
        let about = match &excerpt {
            None => "文档是空的".to_string(),
            Some(_) if !attach => "提问时不带文档的内容".to_string(),
            Some(excerpt) if self.assistant.has_sent(excerpt) => {
                format!("{} · 已在对话里", excerpt.summary())
            }
            Some(excerpt) => excerpt.summary(),
        };
        let has_question = !self.assistant.composer.read(cx).value().trim().is_empty();
        let ready_made = Ask::READY_MADE.map(|ask| {
            let id = match ask {
                Ask::Explain => "assistant-explain",
                Ask::Summarize => "assistant-summarize",
                Ask::Translate => "assistant-translate",
                Ask::Ask => "assistant-ask",
            };
            Button::new(id)
                .ghost()
                .xsmall()
                .label(ask.label())
                .disabled(answering || nothing_to_ask_about)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.ask_assistant(ask, window, cx);
                }))
        });

        // What a request is about, and whether it goes with a question
        // typed below. It can be long, and is cut short before it pushes
        // anything else out of the panel.
        let attached = attach && !nothing_to_ask_about;
        let attachment = h_flex()
            .id("assistant-attach")
            .test_support()
            .min_w_0()
            .gap_1()
            .px_1p5()
            .h(px(22.))
            .rounded(radius)
            .text_xs()
            .text_color(if attached { muted } else { muted.opacity(0.6) })
            .when(!nothing_to_ask_about, |this| {
                this.cursor_pointer()
                    .hover(|style| style.bg(muted.opacity(0.12)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.assistant.attach = !this.assistant.attach;
                        cx.notify();
                    }))
            })
            .child(
                Icon::new(if attached {
                    IconName::Paperclip
                } else {
                    IconName::Unlink
                })
                .xsmall()
                .flex_shrink_0(),
            )
            .child(div().min_w_0().truncate().child(about))
            .tooltip(|window, cx| Tooltip::new("提问时带上这些文字；点一下切换").build(window, cx));

        v_flex()
            .id("assistant-composer")
            .test_support()
            .flex_shrink_0()
            .px_2()
            .pb_2()
            .gap_1p5()
            .child(h_flex().gap_1().children(ready_made))
            .child(
                // A field in the page's color, like the search field of the
                // sidebar, rather than an outlined one.
                v_flex()
                    .p_1()
                    .rounded(radius + px(4.))
                    .bg(self.chrome_surface(field, cx))
                    .child(attachment)
                    .child(
                        h_flex()
                            .items_end()
                            .gap_1()
                            .child(
                                div().flex_1().min_w_0().child(
                                    Textarea::new(&self.assistant.composer)
                                        .small()
                                        .appearance(false)
                                        .bordered(false),
                                ),
                            )
                            .child(if answering {
                                Button::new("assistant-stop")
                                    .small()
                                    .icon(IconName::Square)
                                    .tooltip("停止")
                                    .on_click(cx.listener(|this, _, _, cx| this.stop_answer(cx)))
                            } else {
                                Button::new("assistant-send")
                                    .primary()
                                    .small()
                                    .icon(IconName::ArrowUp)
                                    .tooltip("发送（↩）")
                                    .disabled(!has_question)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_question(window, cx);
                                    }))
                            }),
                    ),
            )
            .into_any_element()
    }
}

/// The size of the text of an answer.
const ANSWER_FONT_SIZE: Pixels = px(14.);
