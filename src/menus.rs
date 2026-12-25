//! The macOS menu bar.

use gpui_kit::component::{
    Theme,
    input::{Copy, Cut, Paste, Redo, Replace, Search, SelectAll, Undo},
};
use gpui_kit::{App, Menu, MenuItem, OsAction, SystemMenuType};

use crate::{
    actions::*,
    settings::{Appearance, Settings},
};

pub fn init(cx: &mut App) {
    cx.set_menus(menus());
    // The appearance submenu shows a check mark that follows the theme.
    cx.observe_global::<Theme>(|cx| cx.set_menus(menus()))
        .detach();
}

/// Sets the menus anew, as after a command was given another key: the
/// keys beside the items are read when the menus are set.
pub fn refresh(cx: &mut App) {
    cx.set_menus(menus());
}

fn menus() -> Vec<Menu> {
    let appearance = Settings::load().appearance;

    vec![
        Menu {
            name: "fastText".into(),
            items: vec![
                MenuItem::action("关于 fastText", About),
                MenuItem::separator(),
                MenuItem::action("设置…", ToggleSettings),
                MenuItem::separator(),
                MenuItem::os_submenu("服务", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action("退出 fastText", Quit),
            ],
            disabled: false,
        },
        Menu {
            name: "文件".into(),
            items: vec![
                MenuItem::action("新建", NewDocument),
                MenuItem::action("打开…", OpenFile),
                MenuItem::action("打开文件夹…", OpenFolder),
                MenuItem::action("关闭文件夹", CloseFolder),
                MenuItem::separator(),
                MenuItem::action("在文件夹里新建文件", NewFile::HERE),
                MenuItem::action("新建文件夹", NewFolder::HERE),
                MenuItem::separator(),
                MenuItem::action("保存", Save),
                MenuItem::action("另存为…", SaveAs),
                MenuItem::action("重命名…", RenameDocument::ACTIVE),
                MenuItem::separator(),
                MenuItem::action("在访达中显示", RevealInFinder),
                MenuItem::separator(),
                MenuItem::action("推送到飞书", PushToFeishu),
                MenuItem::action("从飞书拉回改动", PullFromFeishu),
                MenuItem::action("从飞书链接打开…", OpenFromFeishuLink),
                MenuItem::action("飞书设置…", OpenFeishuSettings),
                MenuItem::separator(),
                MenuItem::action("关闭标签页", CloseDocument),
                MenuItem::action("关闭其他标签页", CloseDocuments::of(Closing::Others)),
                MenuItem::action("关闭已保存的标签页", CloseDocuments::of(Closing::Saved)),
                MenuItem::action("关闭全部标签页", CloseDocuments::of(Closing::All)),
            ],
            disabled: false,
        },
        Menu {
            name: "编辑".into(),
            items: vec![
                MenuItem::os_action("撤销", Undo, OsAction::Undo),
                MenuItem::os_action("重做", Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("剪切", Cut, OsAction::Cut),
                MenuItem::os_action("拷贝", Copy, OsAction::Copy),
                MenuItem::os_action("粘贴", Paste, OsAction::Paste),
                MenuItem::os_action("全选", SelectAll, OsAction::SelectAll),
                MenuItem::action("选中这一段", SelectParagraph),
                MenuItem::separator(),
                MenuItem::action("查找…", Search),
                MenuItem::action("查找并替换…", Replace),
                MenuItem::action("在所有笔记中搜索…", SearchFolder),
            ],
            disabled: false,
        },
        Menu {
            name: "格式".into(),
            items: vec![
                MenuItem::action("加粗", Bold),
                MenuItem::action("斜体", Italic),
                MenuItem::action("删除线", Strikethrough),
                MenuItem::action("行内代码", InlineCode),
                MenuItem::separator(),
                MenuItem::action("链接", InsertLink),
                MenuItem::action("下划线", ToggleUnderline),
                MenuItem::submenu(Menu {
                    name: "高亮".into(),
                    items: vec![
                        MenuItem::action(HIGHLIGHT_NAMES[0], Highlight),
                        MenuItem::action(HIGHLIGHT_NAMES[1], HighlightGreen),
                        MenuItem::action(HIGHLIGHT_NAMES[2], HighlightBlue),
                        MenuItem::action(HIGHLIGHT_NAMES[3], HighlightPurple),
                        MenuItem::action(HIGHLIGHT_NAMES[4], HighlightOrange),
                        MenuItem::action(HIGHLIGHT_NAMES[5], HighlightRed),
                        MenuItem::action(HIGHLIGHT_NAMES[6], HighlightGray),
                        MenuItem::separator(),
                        MenuItem::action(CLEAR_HIGHLIGHT_NAME, ClearHighlight),
                    ],
                    disabled: false,
                }),
                MenuItem::action("图片", InsertImage),
                MenuItem::action("从文件插入图片…", InsertImageFile),
                MenuItem::separator(),
                MenuItem::submenu(Menu {
                    name: "标题".into(),
                    items: vec![
                        MenuItem::action("一级标题", Heading1),
                        MenuItem::action("二级标题", Heading2),
                        MenuItem::action("三级标题", Heading3),
                        MenuItem::action("四级标题", Heading4),
                        MenuItem::action("五级标题", Heading5),
                        MenuItem::action("六级标题", Heading6),
                    ],
                    disabled: false,
                }),
                MenuItem::action("引用", Quote),
                MenuItem::action("无序列表", BulletList),
                MenuItem::action("有序列表", OrderedList),
                MenuItem::action("任务列表", TaskList),
                MenuItem::separator(),
                MenuItem::action("代码块", CodeBlock),
                MenuItem::action("分隔线", HorizontalRule),
                MenuItem::separator(),
                // All but the first act on the table being edited in the
                // live view, and are offered only while there is one.
                MenuItem::submenu(Menu {
                    name: "表格".into(),
                    items: vec![
                        MenuItem::action("插入表格", Table),
                        MenuItem::separator(),
                        MenuItem::action("在上方插入行", InsertRowAbove),
                        MenuItem::action("在下方插入行", InsertRowBelow),
                        MenuItem::action("在左侧插入列", InsertColumnLeft),
                        MenuItem::action("在右侧插入列", InsertColumnRight),
                        MenuItem::separator(),
                        MenuItem::action("删除行", DeleteRow),
                        MenuItem::action("删除列", DeleteColumn),
                        MenuItem::action("删除表格", DeleteTable),
                        MenuItem::separator(),
                        MenuItem::action("左对齐", AlignColumnLeft),
                        MenuItem::action("居中", AlignColumnCenter),
                        MenuItem::action("右对齐", AlignColumnRight),
                    ],
                    disabled: false,
                }),
            ],
            disabled: false,
        },
        Menu {
            name: "视图".into(),
            items: vec![
                MenuItem::action("即时渲染", ShowLive),
                MenuItem::action("源码", ShowEditor),
                MenuItem::action("源码与预览", ShowSplit),
                MenuItem::action("仅预览", ShowPreview),
                MenuItem::separator(),
                MenuItem::action("切换源码模式", ToggleSource),
                MenuItem::action("切换预览", ToggleEditorPreview),
                MenuItem::separator(),
                MenuItem::action("显示或隐藏侧边栏", ToggleSidebar),
                MenuItem::action("侧边栏：文件", ShowListOfFiles),
                MenuItem::action("侧边栏：文件夹", ShowFiles),
                MenuItem::action("侧边栏：大纲", ShowOutline),
                MenuItem::separator(),
                MenuItem::action("显示行号", ToggleLineNumbers),
                MenuItem::separator(),
                MenuItem::action("编辑块的背景颜色…", ChooseEditingBackground),
                MenuItem::action("壁纸图片…", ChooseEditingImage),
                MenuItem::action("恢复默认背景", ResetEditingBackground),
                MenuItem::separator(),
                MenuItem::action("放大", ZoomIn),
                MenuItem::action("缩小", ZoomOut),
                MenuItem::action("实际大小", ZoomReset),
                MenuItem::separator(),
                MenuItem::submenu(Menu {
                    name: "外观".into(),
                    items: vec![
                        MenuItem::action("切换浅色与深色", ToggleAppearance),
                        MenuItem::separator(),
                        MenuItem::action("跟随系统", FollowSystemAppearance)
                            .checked(appearance == Appearance::System),
                        MenuItem::action("浅色", UseLightAppearance)
                            .checked(appearance == Appearance::Light),
                        MenuItem::action("深色", UseDarkAppearance)
                            .checked(appearance == Appearance::Dark),
                    ],
                    disabled: false,
                }),
                MenuItem::separator(),
                MenuItem::action("下一个标签页", NextDocument),
                MenuItem::action("上一个标签页", PreviousDocument),
            ],
            disabled: false,
        },
        // What these act on is the selection, or the whole document when
        // nothing is selected.
        Menu {
            name: "AI".into(),
            items: vec![
                MenuItem::action("解释", ExplainWithAssistant),
                MenuItem::action("总结", SummarizeWithAssistant),
                MenuItem::action("翻译", TranslateWithAssistant),
                MenuItem::action("提问…", AskAssistant),
                MenuItem::separator(),
                MenuItem::action("显示或隐藏 AI 面板", ToggleAssistant),
                MenuItem::separator(),
                MenuItem::action("模型设置…", OpenAssistantSettings),
            ],
            disabled: false,
        },
        Menu {
            name: "帮助".into(),
            items: vec![MenuItem::action("Markdown 语法速览", OpenSyntaxGuide)],
            disabled: false,
        },
    ]
}
