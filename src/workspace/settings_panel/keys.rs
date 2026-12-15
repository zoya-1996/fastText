//! The page of keys: each command with the key it is on, to be given
//! another. Recording a key is in `workspace/shortcuts.rs`.

use super::*;

impl Workspace {
    /// The commands, each with its key: pressed, the key waits for the one
    /// to take its place.
    pub(super) fn render_shortcuts_page(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (muted, well, radius) = (theme.muted_foreground, theme.background, theme.radius);
        let (marked, on_marked, failed) = (theme.primary, theme.primary_foreground, theme.danger);
        let os = cx.platform_info().os;
        let recording = self.recording_key_for();
        let trouble = self.key_trouble();
        let line = |command: &'static Command| {
            let key = self.command_key(command);
            let waits = recording == Some(command.id);
            let shown: SharedString = if waits {
                "按下新的键…".into()
            } else {
                match Keystroke::parse_with_os(key, os) {
                    Ok(keystroke) if !key.is_empty() => Kbd::format(&keystroke).into(),
                    _ => "未设置".into(),
                }
            };
            let why = trouble
                .filter(|(id, _)| *id == command.id)
                .map(|(_, why)| SharedString::from(why.to_string()));
            h_flex()
                .min_h(px(40.))
                .py_1()
                .gap_4()
                .justify_between()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(NAME_MIN_WIDTH)
                        .child(command.name.trim_end_matches('…'))
                        .when_some(why, |this, why| {
                            this.child(div().text_xs().text_color(failed).child(why))
                        }),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_1()
                        // Back to the key it comes with, where it has
                        // another.
                        .when(self.has_own_key(command), |this| {
                            this.child(
                                Button::new(ElementId::Name(
                                    format!("reset-key-{}", command.id).into(),
                                ))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Undo2)
                                .tooltip("恢复默认")
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if let Err(why) = this.reset_command_key(command.id, cx) {
                                            this.shortcuts.trouble = Some((command.id, why));
                                            cx.notify();
                                        }
                                    },
                                )),
                            )
                        })
                        .child(
                            h_flex()
                                .id(ElementId::Name(format!("key-{}", command.id).into()))
                                .test_support()
                                .h(px(26.))
                                .min_w(px(56.))
                                .px_2()
                                .justify_center()
                                .rounded(radius)
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .map(|cap| {
                                    if waits {
                                        cap.bg(marked).text_color(on_marked)
                                    } else if key.is_empty() {
                                        cap.bg(well).text_color(muted)
                                    } else {
                                        cap.bg(well)
                                            .hover(move |style| style.bg(well.opacity(0.55)))
                                    }
                                })
                                .child(shown)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.record_key_for(command, cx);
                                })),
                        ),
                )
        };
        let mut page = groups();
        for (ix, name) in actions::COMMAND_GROUPS.into_iter().enumerate() {
            let card = actions::COMMANDS
                .iter()
                .filter(|command| command.group == name)
                .fold(self.card(cx).py_2(), |card, command| {
                    card.child(line(command))
                });
            // What undoes all of it is at the head of the list.
            page = page.child(if ix == 0 && !self.shortcuts.own.is_empty() {
                headed_group(
                    name,
                    Button::new("reset-all-keys")
                        .ghost()
                        .xsmall()
                        .label("全部恢复默认")
                        .on_click(cx.listener(|this, _, _, cx| this.reset_all_keys(cx)))
                        .into_any_element(),
                    card,
                    cx,
                )
            } else {
                group(Some(name), card, cx)
            });
        }
        page
    }
}
