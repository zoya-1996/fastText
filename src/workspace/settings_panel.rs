//! The settings: what the window looks like, in one place. They open from
//! the button at the right end of the title bar, as a page of their own in
//! everything between the title bar and the status bar.
//!
//! Down its left side, where the sidebar was, are the kinds of setting; the
//! rest of the window has the ones of the kind chosen, in a column down the
//! middle: a large title, a line about it, and the settings in groups, each
//! group a card a shade off the page and each setting a row of it, what it
//! is on the left and its control on the right. Nothing is tucked away
//! behind a second click except the palette of colors.
//!
//! The page lets the wallpaper through as the panes do, so that what is set
//! shows at once. While it is open it has the keyboard: nothing typed
//! reaches the document hidden under it. Escape, the way back at the top
//! of its side, and the button that opened it all close it.

mod ai_page;
mod appearance;
mod editor;
mod feishu_page;
mod general;
mod keys;
mod parts;

use parts::*;

use std::{path::Path, sync::Arc};

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    color_picker::ColorPicker,
    h_flex,
    input::Input,
    kbd::Kbd,
    menu::{DropdownMenu as _, PopupMenuItem},
    notification::Notification,
    select::Select,
    slider::Slider,
    switch::Switch,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

use super::{
    AiCheck, AiSetup, FeishuPush, FeishuSetup, FileOrder, ModelList, Workspace,
    chrome::abbreviate_home,
};
use crate::{
    actions::{self, Command, *},
    ai, feishu, pictures,
    settings::{
        Appearance, BlockStyle, BodyFont, FileSort, ImagePlacement, LineEndings, LineSpacing,
        PageWidth, Settings,
    },
    sky,
};

/// How wide the list of kinds down its left side is: as wide as the
/// sidebar it takes the place of, and narrower in a window that has
/// little room.
const KINDS_WIDTH: Pixels = px(240.);
const NARROW_KINDS_WIDTH: Pixels = px(168.);
/// Below this width the window counts as having little room: the side and
/// the margins give way to the settings.
const NARROW_WINDOW: Pixels = px(900.);
/// The least a setting's name keeps beside its control.
const NAME_MIN_WIDTH: Pixels = px(96.);
/// How wide the column of settings is at most.
const COLUMN_WIDTH: Pixels = px(720.);
/// How high a row is at least.
const ROW_HEIGHT: Pixels = px(64.);
/// How wide a slider in a row is.
const SLIDER_WIDTH: Pixels = px(240.);
/// How large the small picture of a picture is.
const THUMBNAIL: (Pixels, Pixels) = (px(112.), px(70.));
/// How wide the names of a form's lines are, and how high a field in one
/// is: a name is level with the first line of what it names.
const FORM_NAME_WIDTH: Pixels = px(52.);
const FIELD_HEIGHT: Pixels = px(32.);
/// How wide the names of the facts about a choice are, set under it.
const FACT_NAME_WIDTH: Pixels = px(60.);
/// How tall the list of models may open.
const MENU_HEIGHT: Pixels = px(320.);

/// The kinds of setting, each a page of its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SettingsPage {
    /// How the app behaves, whatever is open in it.
    #[default]
    General,
    /// What the window looks like: the theme, how text is set, the block
    /// being edited, the wallpaper and the startup animation.
    Appearance,
    /// How writing behaves: what a press on text does, what shows over a
    /// selection, and what is done with pictures put into a document.
    Editor,
    /// The keys of commands.
    Shortcuts,
    /// The service the assistant asks.
    Assistant,
    /// The user's Feishu, which documents are pushed to.
    Feishu,
}

impl Workspace {
    /// Whether the settings are showing.
    pub fn settings_are_open(&self) -> bool {
        self.settings_open
    }

    /// Opens the settings, or closes them. Open, they have the keyboard;
    /// closed, it goes back to the document.
    pub(super) fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = !self.settings_open;
        if self.settings_open {
            self.settings_focus.focus(window, cx);
            self.prepare_settings_page(window, cx);
        } else {
            // What was typed into a field and not left yet counts.
            self.commit_ai_fields(window, cx);
            self.commit_feishu_fields(window, cx);
            self.commit_picture_fields(cx);
            self.shortcuts.stop_recording();
            self.focus_active_pane(window, cx);
        }
        cx.notify();
    }

    /// Reads what the page showing keeps out of the settings, the first
    /// time it is about to be seen: keys are not read before they are
    /// needed.
    fn prepare_settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.settings_page {
            SettingsPage::Assistant => self.prepare_ai_fields(window, cx),
            SettingsPage::Feishu => self.prepare_feishu_fields(window, cx),
            _ => {}
        }
    }

    /// Opens the palette of colors, which is in the settings.
    pub(super) fn choose_editing_background(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_open = true;
        self.settings_page = SettingsPage::Appearance;
        self.settings_focus.focus(window, cx);
        self.editing_background
            .update(cx, |picker, cx| picker.set_open(true, cx));
        cx.notify();
    }

    pub(super) fn render_settings(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if !self.settings_open {
            return None;
        }
        let narrow = window.viewport_size().width < NARROW_WINDOW;
        let page = self.settings_page;
        let (title, about, body) = match page {
            SettingsPage::General => (
                "通用",
                "软件怎么开始、怎么保存，和打开的是哪篇文档无关。",
                self.render_general_page(cx),
            ),
            SettingsPage::Appearance => (
                "外观",
                "窗口和文字的样子：主题、壁纸、正在编辑的那一块、字体、字号、行距、页面宽度和启动动画。",
                self.render_appearance_page(cx),
            ),
            SettingsPage::Editor => (
                "编辑",
                "写的时候怎么反应：选中文字时出不出工具条，放进文档的图片放到哪里。",
                self.render_editor_page(cx),
            ),
            SettingsPage::Shortcuts => (
                "快捷键",
                "每个命令的键。点右边的键，再按下新的组合；Esc 取消，⌫ 不要快捷键。",
                self.render_shortcuts_page(cx),
            ),
            SettingsPage::Assistant => (
                "AI",
                "用你自己的密钥，让模型解释、总结、翻译文档；内容只发给你填的服务。",
                self.render_assistant_page(window, cx),
            ),
            SettingsPage::Feishu => (
                "飞书",
                "把文档推送成飞书云文档，放进你自己的空间。用的是你自己建的飞书应用，内容只发给飞书。",
                self.render_feishu_page(cx),
            ),
        };
        let theme = cx.theme();
        let (marked, on_marked, muted) = (
            theme.sidebar_accent,
            theme.sidebar_accent_foreground,
            theme.muted_foreground,
        );
        let radius = theme.radius;
        let side = self.chrome_surface(theme.sidebar, cx);
        let page_color = self.chrome_surface(theme.background, cx);
        let entry = |id: &'static str, icon: IconName, label: &'static str| {
            h_flex()
                .id(id)
                .test_support()
                .flex_shrink_0()
                .h(px(36.))
                .px_3()
                .gap_3()
                .rounded(radius + px(2.))
                .cursor_pointer()
                .child(Icon::new(icon).size(px(16.)))
                .child(label)
        };
        let kind = |id: &'static str, icon: IconName, label: &'static str, this_page| {
            entry(id, icon, label)
                .map(|kind| {
                    if page == this_page {
                        kind.bg(marked)
                            .text_color(on_marked)
                            .font_weight(FontWeight::MEDIUM)
                    } else {
                        kind.hover(move |style| style.bg(marked.opacity(0.6)))
                    }
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.shortcuts.stop_recording();
                    this.settings_page = this_page;
                    this.prepare_settings_page(window, cx);
                    cx.notify();
                }))
        };

        Some(
            h_flex()
                .id("settings-panel")
                .test_support()
                .track_focus(&self.settings_focus)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .items_stretch()
                .text_sm()
                .text_color(theme.foreground)
                // The document is hidden under the page, and out of reach.
                .occlude()
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        this.toggle_settings(window, cx);
                    }
                }))
                .child(
                    v_flex()
                        .flex_shrink_0()
                        .w(if narrow {
                            NARROW_KINDS_WIDTH
                        } else {
                            KINDS_WIDTH
                        })
                        .px_3()
                        .pt_3()
                        .gap_0p5()
                        .bg(side)
                        .text_color(theme.sidebar_foreground)
                        .child(
                            entry("close-settings", IconName::ArrowLeft, "返回文档")
                                .text_color(muted)
                                .hover(move |style| style.bg(marked.opacity(0.6)))
                                .tooltip(|window, cx| Tooltip::new("返回（Esc）").build(window, cx))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_settings(window, cx);
                                })),
                        )
                        .child(div().flex_shrink_0().h_3())
                        .child(kind(
                            "settings-general",
                            IconName::SlidersHorizontal,
                            "通用",
                            SettingsPage::General,
                        ))
                        .child(kind(
                            "settings-appearance",
                            IconName::Palette,
                            "外观",
                            SettingsPage::Appearance,
                        ))
                        .child(kind(
                            "settings-editor",
                            IconName::SquarePen,
                            "编辑",
                            SettingsPage::Editor,
                        ))
                        .child(kind(
                            "settings-shortcuts",
                            IconName::Keyboard,
                            "快捷键",
                            SettingsPage::Shortcuts,
                        ))
                        // The services the app reaches, apart from what is
                        // its own.
                        .child(div().flex_shrink_0().h_3())
                        .child(kind(
                            "settings-assistant",
                            IconName::Bot,
                            "AI",
                            SettingsPage::Assistant,
                        ))
                        .child(kind(
                            "settings-feishu",
                            IconName::Send,
                            "飞书",
                            SettingsPage::Feishu,
                        )),
                )
                .child(
                    div()
                        .id("settings-rows")
                        .test_support()
                        .flex_1()
                        .min_w_0()
                        .bg(page_color)
                        .overflow_y_scroll()
                        .child(
                            // A column down the middle, as a page of text
                            // is: rows stretched across a wide window would
                            // put each control far from what it is for.
                            v_flex()
                                .w_full()
                                .items_center()
                                .map(|this| if narrow { this.px_5() } else { this.px_10() })
                                .child(
                                    v_flex()
                                        .w_full()
                                        .max_w(COLUMN_WIDTH)
                                        .map(|this| if narrow { this.pt_6() } else { this.pt_10() })
                                        .pb_16()
                                        .gap_8()
                                        .child(
                                            h_flex().gap_4().items_end().justify_between().child(
                                                v_flex()
                                                    .min_w_0()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_2xl()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child(title),
                                                    )
                                                    .child(div().text_color(muted).child(about)),
                                            ),
                                        )
                                        .child(body),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}
