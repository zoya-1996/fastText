//! The page where the service the AI panel asks is set up: which one, its
//! key, the model, and whether it answers. What the fields do is in
//! `workspace/assistant.rs`.

use super::*;

impl Workspace {
    /// The service the assistant asks: which, where it is, the key to it,
    /// and which of its models, in that order.
    ///
    /// What the service chosen needs filled in is a form, each field as
    /// wide as the card, since addresses and keys are long. How far the
    /// setting up has come is said at the foot of the card, beside the
    /// two things to do about it.
    pub(super) fn render_assistant_page(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let heading = v_flex()
            .gap_1()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("服务连接"),
            )
            .child(about("选择服务商并配置访问凭证", cx));
        let connection = self
            .card(cx)
            .px_0()
            .py_0()
            .overflow_hidden()
            .child(
                v_flex()
                    .px_5()
                    .pt_5()
                    .pb_4()
                    .gap_5()
                    .child(heading)
                    .child(self.ai_service_part(cx))
                    .child(self.ai_address_part(cx))
                    .child(self.ai_key_part(cx))
                    .child(self.ai_model_part(cx)),
            )
            .child(self.ai_connection_foot(cx));
        groups().child(group(None, connection, cx)).child(group(
            Some("使用"),
            self.ai_use_card(window, cx),
            cx,
        ))
    }

    /// The service: one line that says which, and opens on all of them by
    /// where they run, to be searched by name.
    fn ai_service_part(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        part("服务商", None)
            .child(
                div()
                    .id("ai-provider")
                    .test_support()
                    .w_full()
                    .rounded(theme.radius + px(2.))
                    .bg(theme.background)
                    .child(
                        Select::new(&self.assistant.service)
                            .appearance(false)
                            .placeholder("选择服务商")
                            .search_placeholder("搜索服务商")
                            .menu_max_h(MENU_HEIGHT),
                    ),
            )
            .child(about("支持国内、国外、本机和自定义服务", cx))
    }

    /// The key, and the way to where the service hands one out.
    fn ai_key_part(&self, cx: &mut Context<Self>) -> Div {
        let config = &self.assistant.config;
        let (muted, link) = (cx.theme().muted_foreground, cx.theme().link);
        let get_key = ai::keys_page(&config.provider).map(|page| {
            h_flex()
                .id("ai-get-key")
                .test_support()
                .gap_0p5()
                .text_xs()
                .text_color(link)
                .cursor_pointer()
                .child("获取密钥")
                .child(Icon::new(IconName::ArrowUpRight).xsmall())
                .on_click(move |_, _, cx| cx.open_url(page))
                .into_any_element()
        });
        part("API 密钥", get_key)
            .child(field(
                "ai-key",
                Input::new(&self.assistant.key).mask_toggle(),
                cx,
            ))
            .child(
                h_flex()
                    .gap_1()
                    .text_xs()
                    .text_color(muted)
                    .child(Icon::new(IconName::Lock).xsmall())
                    .child(if config.needs_key() {
                        "密钥只保存在这台电脑上"
                    } else {
                        "本机的服务不需要密钥"
                    }),
            )
    }

    /// The model: typed, or picked from what the service lists.
    fn ai_model_part(&self, cx: &mut Context<Self>) -> Div {
        let models = &self.assistant.models;
        let about_model: SharedString = match models {
            ModelList::NotAsked => {
                "可以手动输入模型名称，也可以点“获取模型”向服务商要一份列表来选".into()
            }
            ModelList::Asking => "正在向服务商要列表…".into(),
            ModelList::Listed(models) => format!(
                "服务商列出了 {} 个：点输入框右边的箭头选，先输入几个字可以筛选",
                models.len()
            )
            .into(),
            ModelList::Failed(why) => format!("没要到列表（{why}），直接输入模型名称").into(),
        };
        let model_field = Input::new(&self.assistant.model);
        let model_field = match models {
            ModelList::Listed(models) => model_field.suffix(
                div()
                    .id("ai-models")
                    .test_support()
                    .child(self.ai_models_menu(models, cx)),
            ),
            _ => model_field,
        };
        part("模型", None)
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(field("ai-model", model_field, cx)),
                    )
                    .child(soft(
                        Button::new("ai-list-models")
                            .icon(IconName::RefreshCw)
                            .label("获取模型")
                            .loading(*models == ModelList::Asking)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.list_ai_models(window, cx)),
                            ),
                        cx,
                    )),
            )
            .child(about(about_model, cx))
    }

    /// The arrow at the end of the model's field, which opens on what the
    /// service lists. With some of a name typed, the list is of the ones
    /// that have it.
    fn ai_models_menu(
        &self,
        models: &[String],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let workspace = cx.weak_entity();
        let current = self.assistant.config.model.clone();
        let typed = self.assistant.model.read(cx).value().trim().to_lowercase();
        let narrowed: Vec<_> = models
            .iter()
            .filter(|model| model.to_lowercase().contains(&typed))
            .cloned()
            .collect();
        // A name typed in full, or one no model has, narrows nothing: the
        // whole list is there to choose another from.
        let offered = if narrowed.is_empty() || models.contains(&current) {
            models.to_vec()
        } else {
            narrowed
        };
        Button::new("ai-models-menu")
            .ghost()
            .xsmall()
            .icon(IconName::ChevronDown)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let mut menu = menu.scrollable(true).max_h(MENU_HEIGHT);
                for model in &offered {
                    let workspace = workspace.clone();
                    let name = model.clone();
                    menu = menu.item(
                        PopupMenuItem::new(model.clone())
                            .checked(*model == current)
                            .on_click(move |_, window, cx| {
                                _ = workspace.update(cx, |this, cx| {
                                    this.set_ai_model(&name, window, cx);
                                });
                            }),
                    );
                }
                menu
            })
    }

    /// The address of the service, filled in with the service chosen. It
    /// comes first of what is typed: the key and the model are the ones
    /// that service hands out.
    fn ai_address_part(&self, cx: &mut Context<Self>) -> Div {
        part("API 地址", None)
            .child(field("ai-address", Input::new(&self.assistant.address), cx))
            .child(about(
                match self.assistant.config.protocol {
                    ai::Protocol::OpenAi => "base URL，一般到 /v1 为止",
                    ai::Protocol::Anthropic => "base URL，到域名为止",
                },
                cx,
            ))
    }

    /// The foot of the card: how the setting up stands, and the two things
    /// to do about it. A shade toward the page sets it off, not a line.
    ///
    /// Only the model having answered says that the service works; "to be
    /// tried" claims no more than it says.
    fn ai_connection_foot(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (muted, well) = (theme.muted_foreground, theme.background);
        let (waiting, connected, failed) = (theme.warning, theme.success, theme.danger);
        let model = &self.assistant.config.model;

        let setup = self.ai_setup(cx);
        let (state, state_color) = match setup {
            AiSetup::NoService => ("还没选服务商", muted),
            AiSetup::NoAddress => ("还差 API 地址", muted),
            AiSetup::NoKey => ("还差 API 密钥", muted),
            AiSetup::NoModel => ("还差模型", muted),
            AiSetup::Filled => ("待测试", waiting),
            AiSetup::Checking => ("正在测试…", muted),
            AiSetup::Connected => ("已连通", connected),
            AiSetup::Failed => ("没通过", failed),
        };
        let can_try = !matches!(
            setup,
            AiSetup::NoService | AiSetup::NoAddress | AiSetup::NoKey | AiSetup::NoModel
        );
        // Something to clear: a service chosen, or a key typed.
        let can_clear = self.assistant.config != ai::Config::default()
            || !self.assistant.key.read(cx).value().trim().is_empty();
        let check = &self.assistant.check;
        let (tried, tried_color): (SharedString, Hsla) = match check {
            AiCheck::NotRun if can_try => {
                ("向模型问一声“你好”，验证当前服务是否可用".into(), muted)
            }
            AiCheck::NotRun => ("上面几项填好之后可以测试".into(), muted),
            AiCheck::Running => (format!("正在等 {model} 回答…").into(), muted),
            AiCheck::Passed => (format!("{model} 回答了，可以用").into(), connected),
            AiCheck::Failed(why) => (why.clone().into(), failed),
        };
        h_flex()
            .px_5()
            .py_3()
            .gap_3()
            .bg(well.opacity(0.45))
            .child(
                h_flex()
                    .id("ai-state")
                    .test_support()
                    .flex_shrink_0()
                    .gap_2()
                    .child(div().size(px(7.)).rounded_full().bg(state_color))
                    .child(div().font_weight(FontWeight::MEDIUM).child(state)),
            )
            .child(
                // A column, so that what a service said, which can be long,
                // goes on to further lines.
                v_flex()
                    .id("ai-check-result")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(tried_color)
                    .child(tried),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .child(soft(
                        Button::new("ai-clear")
                            .label("清除设置")
                            .disabled(!can_clear)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ask_to_clear_ai_settings(window, cx);
                            })),
                        cx,
                    ))
                    .child(soft(
                        Button::new("ai-check")
                            .label("测试连接")
                            .loading(*check == AiCheck::Running)
                            .disabled(!can_try)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.check_ai(window, cx);
                            })),
                        cx,
                    ))
                    // What is typed is kept as each field is left; this
                    // keeps it now, and says so.
                    .child(Button::new("ai-save").primary().label("保存设置").on_click(
                        cx.listener(|this, _, window, cx| {
                            this.commit_ai_fields(window, cx);
                            window.push_notification(Notification::success("已保存。"), cx);
                        }),
                    )),
            )
    }

    /// How the assistant is come to: from a selection, and from its panel,
    /// with the key the panel is bound to as this system writes it.
    fn ai_use_card(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let (radius, well) = (cx.theme().radius, cx.theme().background);
        let panel_key = Kbd::binding_for_action(&ToggleAssistant, Some(WORKSPACE_CONTEXT), window);
        self.card(cx)
            .child(
                row(
                    "选中文字时提示",
                    Some("解释、总结、翻译、提问都在右键菜单的“AI”里。打开后，选中文字时还会在上方浮出这几项"),
                    cx,
                )
                .child(
                    Switch::new("ai-on-selection")
                        .checked(self.assistant.on_selection)
                        .on_click(cx.listener(|this, offered: &bool, _, cx| {
                            this.set_assistant_on_selection(*offered, cx);
                        })),
                ),
            )
            .child(
                row(
                    "AI 面板",
                    Some("在窗口右侧，随时打开或收起；菜单栏的“AI”里也有"),
                    cx,
                )
                // A key cap in the color of the wells, like the fields.
                .children(panel_key.map(|key| {
                    h_flex()
                        .flex_shrink_0()
                        .h(px(24.))
                        .px_2()
                        .rounded(radius)
                        .bg(well)
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .child(key.appearance(false))
                })),
            )
    }
}

/// One part of the form: what it is called, with whatever belongs at the
/// other end of that line; what is filled in and a line about it go under
/// it. The names are over the fields and not beside them, which leaves
/// the fields the whole width.
fn part(name: &'static str, beside: Option<AnyElement>) -> Div {
    v_flex().gap_2().child(
        h_flex()
            .justify_between()
            .child(div().font_weight(FontWeight::MEDIUM).child(name))
            .children(beside),
    )
}
