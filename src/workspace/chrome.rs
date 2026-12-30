//! The bars around the document: title bar, tabs and status bar.

use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, TitleBar,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::RopeExt as _,
    menu::DropdownMenu as _,
    status_bar::StatusBar,
    tooltip::Tooltip,
};
use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

use super::{DEFAULT_PREVIEW_FONT_SIZE, FeishuPush, ViewMode, Workspace, rename::RenamePlace};
use crate::{actions::*, document::Gone};

/// Width the title bar's fixed parts take: the window buttons, the sidebar
/// button, the view switch, the settings button and the "edited" note.
const TITLE_BAR_FIXED_WIDTH: Pixels = px(388.);
/// What the button that pushes to Feishu takes of it as well, where it is.
const PUSH_BUTTON_ROOM: Pixels = px(48.);
/// The most a file name gets before it is cut short.
const TITLE_MAX_WIDTH: Pixels = px(320.);
/// Below this there is no point in showing where the file is.
const LOCATION_MIN_WIDTH: Pixels = px(80.);
/// Height of the tab strip, and of the sidebar's header beside it.
pub(super) const STRIP_HEIGHT: Pixels = px(36.);
/// How much shorter than the strip a tab is, so that its rounded top shows.
const TAB_INSET: Pixels = px(5.);
const TAB_RADIUS: Pixels = px(8.);

/// The well a set of exclusive choices sits in. The choices are ghost
/// buttons, the one in effect `selected`.
///
/// The bars and the sidebar are told apart from the page by their background
/// alone, with no lines between them, and their controls follow suit: a well
/// in the page's color sets a group off from its bar without an outline.
pub(super) fn segmented(cx: &App) -> Div {
    h_flex()
        .flex_shrink_0()
        .gap_0p5()
        .p_0p5()
        .rounded(cx.theme().radius + px(2.))
        .bg(cx.theme().background)
}

impl Workspace {
    pub(super) fn render_title_bar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (title, is_dirty, location) = {
            let document = self.active_document().read(cx);
            let location = document
                .path()
                .and_then(|path| path.parent())
                .map(|dir| abbreviate_home(dir.to_string_lossy().as_ref()));
            (document.title(), document.is_dirty(), location)
        };
        let mode = self.view_mode;
        // Pushing to Feishu is a press away once the user has an app of
        // their own set up for it; to anyone without one it says nothing.
        let pushes = !self.feishu.config.app_id.trim().is_empty();
        let pushing = matches!(self.feishu.push, FeishuPush::Pushing(_));
        let pulls = pushes && self.can_pull_from_feishu(cx);
        let pulling = self.is_pulling_from_feishu();
        // The bar does not shrink its content, so the texts are given the
        // room the window has left after the fixed parts.
        let fixed = TITLE_BAR_FIXED_WIDTH + if pushes { PUSH_BUTTON_ROOM } else { px(0.) };
        let text_room = (window.viewport_size().width - fixed).max(px(0.));
        let title_room = text_room.min(TITLE_MAX_WIDTH);
        let location_room = text_room - title_room;

        let mode_button =
            |id: &'static str, icon: IconName, tooltip: &'static str, shows: ViewMode| {
                Button::new(id)
                    .ghost()
                    .small()
                    .icon(icon)
                    .tooltip(tooltip)
                    .selected(mode == shows)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        // Asking for a view of the document means leaving
                        // the settings that hide it.
                        if this.settings_open {
                            this.toggle_settings(window, cx);
                        }
                        this.set_view_mode(shows, window, cx);
                    }))
            };
        TitleBar::new()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("toggle-sidebar")
                            .ghost()
                            .small()
                            .icon(IconName::PanelLeft)
                            .tooltip("显示或隐藏侧边栏（⌘\\）")
                            .on_click(cx.listener(|this, _, window, cx| {
                                // Over the settings it means "show me the
                                // sidebar": they close, and it is there.
                                if this.settings_open {
                                    this.toggle_settings(window, cx);
                                    if this.sidebar.visible {
                                        return;
                                    }
                                }
                                this.toggle_sidebar(cx)
                            })),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .text_sm()
                            .child(
                                div()
                                    .max_w(title_room)
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(title),
                            )
                            .when(is_dirty, |this| {
                                this.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("— 已编辑"),
                                )
                            })
                            .when_some(
                                location.filter(|_| location_room > LOCATION_MIN_WIDTH),
                                |this, location| {
                                    this.child(
                                        div()
                                            .max_w(location_room)
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(location),
                                    )
                                },
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .pr_2()
                    .child(
                        // The two views that are written in. The other two
                        // are a key or the menu away, and while one of them
                        // is what shows it has its button here as well, so
                        // that the switch always says which view this is.
                        segmented(cx)
                            .id("view-mode")
                            .child(mode_button(
                                "mode-live",
                                IconName::SquarePen,
                                "即时渲染（⌥⌘1）",
                                ViewMode::Live,
                            ))
                            .child(mode_button(
                                "mode-editor",
                                IconName::Code,
                                "源码（⌥⌘2）",
                                ViewMode::Editor,
                            ))
                            .when(mode == ViewMode::Split, |switch| {
                                switch.child(mode_button(
                                    "mode-split",
                                    IconName::Columns2,
                                    "源码与预览（⌥⌘3）",
                                    ViewMode::Split,
                                ))
                            })
                            .when(mode == ViewMode::Preview, |switch| {
                                switch.child(mode_button(
                                    "mode-preview",
                                    IconName::BookOpen,
                                    "仅预览（⌥⌘4）",
                                    ViewMode::Preview,
                                ))
                            }),
                    )
                    // After the views: Feishu is something done with the
                    // document, not a way of looking at it. One button, the
                    // paper plane of Feishu's page of the settings, and what
                    // there is to do in a small menu under it, four
                    // characters each (the menu bar says it at length, with
                    // no button to say it is Feishu's); while it is being
                    // done, a spinner in its place.
                    .when(pushes, |bar| {
                        let busy = pushing || pulling;
                        let focus = self.focus_handle.clone();
                        let muted = cx.theme().muted_foreground;
                        bar.child(
                            segmented(cx).child(
                                // The menu's button is not among the
                                // elements tests find; this is.
                                div().id("feishu-button").test_support().child(
                                    Button::new("feishu-menu-button")
                                        .ghost()
                                        .small()
                                        .loading(busy)
                                        // The plane and a small caret, which
                                        // says a menu is under it. Its own
                                        // content: a button of an icon alone
                                        // is square, and clips the caret.
                                        .when(!busy, |button| {
                                            button.px_1p5().child(
                                                h_flex()
                                                    .gap_0p5()
                                                    .child(Icon::new(IconName::Send).small())
                                                    .child(
                                                        Icon::new(IconName::ChevronDown)
                                                            .xsmall()
                                                            .text_color(muted),
                                                    ),
                                            )
                                        })
                                        .tooltip(if pushing {
                                            "正在推送到飞书…"
                                        } else if pulling {
                                            "正在从飞书拉回改动…"
                                        } else {
                                            "飞书"
                                        })
                                        .dropdown_menu_with_anchor(
                                            Anchor::TopRight,
                                            move |menu, _, _| {
                                                menu.action_context(focus.clone())
                                                    .menu_with_icon(
                                                        "推送飞书",
                                                        IconName::Send,
                                                        Box::new(PushToFeishu),
                                                    )
                                                    .menu_with_icon_and_disabled(
                                                        "拉回改动",
                                                        IconName::Download,
                                                        Box::new(PullFromFeishu),
                                                        !pulls,
                                                    )
                                                    .menu_with_icon(
                                                        "从链接打开…",
                                                        IconName::Link,
                                                        Box::new(OpenFromFeishuLink),
                                                    )
                                                    .separator()
                                                    .menu_with_icon(
                                                        "飞书设置",
                                                        IconName::Settings,
                                                        Box::new(OpenFeishuSettings),
                                                    )
                                            },
                                        ),
                                ),
                            ),
                        )
                    })
                    // The settings are at the foot of the sidebar's strip.
                    // With the sidebar put away there is no strip, and the
                    // way to them is here: a window without a menu bar
                    // would have none but the key.
                    .when(!self.sidebar.visible, |bar| {
                        bar.child(
                            segmented(cx).child(
                                Button::new("settings-button")
                                    .ghost()
                                    .small()
                                    .icon(IconName::Settings)
                                    .tooltip("设置：外观、壁纸、启动动画、AI（⌘,）")
                                    .selected(self.settings_open)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_settings(window, cx)
                                    })),
                            ),
                        )
                    }),
            )
    }

    /// One tab per open document; hidden while there is only one.
    pub(super) fn render_tab_bar(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let renaming_on_a_tab = self
            .renaming
            .as_ref()
            .is_some_and(|renaming| renaming.place == RenamePlace::Tab);
        if self.documents.len() < 2 && !renaming_on_a_tab {
            return None;
        }

        let mut rename_field = self
            .renaming
            .as_ref()
            .filter(|renaming| renaming.place == RenamePlace::Tab)
            .map(|renaming| {
                let input = renaming.input.clone();
                (
                    renaming.document.clone(),
                    self.render_rename_field(&input, cx),
                )
            });
        let tabs = self.documents.iter().enumerate().map(|(ix, open)| {
            let document = open.document.clone();
            let field = rename_field
                .take_if(|(renamed, _)| renamed == &document)
                .map(|(_, field)| field);
            let renaming_here = field.is_some();
            let (title, is_dirty, whole, is_gone) = {
                let document = document.read(cx);
                let title = document.title();
                let whole = with_gone(whole_name(&title, document.path()), document.gone());
                (title, document.is_dirty(), whole, document.is_gone())
            };
            let is_active = ix == self.active;
            let close_target = document.clone();
            let menu_target = document.clone();
            let document_id = document.entity_id();

            h_flex()
                .id(("tab", document.entity_id()))
                .test_support()
                .group("tab")
                .h(STRIP_HEIGHT - TAB_INSET)
                .flex_shrink_0()
                .max_w(px(220.))
                .gap_1p5()
                .pl_3()
                .pr_1p5()
                .rounded_tl(TAB_RADIUS)
                .rounded_tr(TAB_RADIUS)
                .text_sm()
                // The tab showing is part of the page under it.
                .when(is_active, |this| this.bg(cx.theme().background))
                .when(!is_active, |this| {
                    this.text_color(cx.theme().muted_foreground)
                        .hover(|style| style.bg(cx.theme().secondary_hover))
                })
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if let Some(ix) = this.position_of(&document) {
                        this.activate(ix, window, cx);
                    }
                    // A double click names it again; not one in the field,
                    // which selects a word there.
                    if event.click_count() == 2 && !renaming_here {
                        this.start_renaming(document.clone(), RenamePlace::Tab, window, cx);
                    }
                }))
                // A right click offers a new name, and the ways to close:
                // this one, the others, the ones to its right, the saved
                // ones, all.
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.show_closing_menu(&menu_target, false, event.position, window, cx);
                    }),
                )
                .child(match field {
                    Some(field) => field,
                    None => div()
                        .id(("tab-name", document_id))
                        .truncate()
                        .when(is_gone, |this| this.line_through())
                        .child(title)
                        .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
                        .into_any_element(),
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .size_5()
                        .flex()
                        .items_center()
                        .justify_center()
                        // A dot until the pointer asks for the close button;
                        // larger here than on a row of the sidebar.
                        .when(is_dirty, |this| {
                            this.child(crate::ui::unsaved_dot("tab", cx).size_2())
                        })
                        .child(
                            crate::ui::row_close(
                                ("close-tab", close_target.entity_id()),
                                "tab",
                                cx,
                            )
                            .absolute()
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.close_document(
                                        close_target.clone(),
                                        super::Leave::Tab,
                                        window,
                                        cx,
                                    )
                                    .detach_and_log_err(cx);
                                },
                            )),
                        ),
                )
        });

        Some(
            h_flex()
                .id("tab-bar")
                .test_support()
                .flex_shrink_0()
                .h(STRIP_HEIGHT)
                .w_full()
                .items_end()
                .gap_0p5()
                .px_1p5()
                .overflow_x_scroll()
                .bg(self.chrome_surface(cx.theme().tab_bar, cx))
                .children(tabs),
        )
    }

    pub(super) fn render_status_bar(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let line_ending = self.active_document().read(cx).line_ending().name();
        let (stats, position) = {
            let document = self.active_document().read(cx);
            let editor = document.editor().read(cx);
            let position = match self.view_mode {
                ViewMode::Preview => None,
                // The caret is in the block open as source, if any.
                ViewMode::Live => self
                    .active_live()
                    .read(cx)
                    .caret_shown(cx)
                    .map(|offset| editor.text().offset_to_position(offset)),
                ViewMode::Editor | ViewMode::Split => Some(editor.cursor_position()),
            };
            (document.stats(), position)
        };
        let zoom = (self.preview_font_size / DEFAULT_PREVIEW_FONT_SIZE * 100.).round();
        let muted = cx.theme().muted_foreground;

        let mut summary = format!(
            "{} 词 · {} 字符 · {} 行",
            stats.words, stats.characters, stats.lines
        );
        if stats.words > 0 {
            summary.push_str(&format!(" · 约 {} 分钟读完", stats.reading_minutes()));
        }

        StatusBar::new()
            .left(div().text_xs().text_color(muted).child(summary))
            .right(
                h_flex()
                    .gap_3()
                    .text_xs()
                    .text_color(muted)
                    .when_some(position, |this, position| {
                        this.child(format!(
                            "行 {}，列 {}",
                            position.line + 1,
                            position.character + 1
                        ))
                    })
                    .child(
                        Button::new("zoom")
                            .ghost()
                            .xsmall()
                            .label(format!("{zoom}%"))
                            .tooltip("恢复默认字号（⌘0）")
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(ZoomReset), cx);
                            }),
                    )
                    // How the lines of the file end, which is how they are
                    // written back.
                    .child(line_ending)
                    .child("UTF-8"),
            )
    }
}

/// What the pointer over a document's name is told: all of the name, which
/// a tab or a row may cut short, and the folder its file is in.
pub(super) fn whole_name(name: &str, file: Option<&std::path::Path>) -> SharedString {
    match file.and_then(std::path::Path::parent) {
        Some(folder) => format!("{name}\n{}", abbreviate_home(&folder.to_string_lossy())).into(),
        None => name.to_string().into(),
    }
}

/// `whole`, with what is to be known of a document whose file is not
/// where it was, if it is not.
pub(super) fn with_gone(whole: SharedString, gone: Option<&Gone>) -> SharedString {
    match gone {
        Some(Gone::Deleted) => format!("{whole}\n文件已在别处被删除，保存会重新建出它").into(),
        Some(Gone::FolderAway) => format!(
            "{whole}\n找不到它所在的文件夹：移动硬盘拔掉了，或者文件夹改名、移走了。文件夹回来就好了"
        )
        .into(),
        _ => whole,
    }
}

/// Shows a path under the home directory with `~`. Where folders are told
/// apart by `/`: on Windows a path is shown whole, a home is not written
/// `~` there.
pub(super) fn abbreviate_home(path: &str) -> String {
    match std::env::home_dir() {
        Some(home) => match path.strip_prefix(home.to_string_lossy().as_ref()) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
            _ => path.to_string(),
        },
        None => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::path::Path;

    use super::*;

    #[test]
    fn the_whole_name_is_told_with_the_folder_its_file_is_in() {
        let home = std::env::home_dir().unwrap();
        let file = home.join("Documents/mdDoc/智能纪要：王小明的视频会议 2026年12月21日.md");
        assert_eq!(
            whole_name("智能纪要：王小明的视频会议 2026年12月21日.md", Some(&file)).as_ref(),
            "智能纪要：王小明的视频会议 2026年12月21日.md\n~/Documents/mdDoc"
        );
        assert_eq!(
            whole_name("周报.md", Some(Path::new("/tmp/notes/周报.md"))).as_ref(),
            "周报.md\n/tmp/notes"
        );
        // Never saved: only what it is called.
        assert_eq!(whole_name("未命名1.md", None).as_ref(), "未命名1.md");
    }
}
