//! GitHub-style alerts: a blockquote opening with `[!NOTE]` and its siblings.

use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, h_flex, text::MarkdownExtensions, v_flex,
};
use gpui_kit::{assets::IconName, *};

#[derive(Clone, Copy)]
enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl AlertKind {
    const ALL: [Self; 5] = [
        Self::Note,
        Self::Tip,
        Self::Important,
        Self::Warning,
        Self::Caution,
    ];

    /// The name written in the marker, matched without regard to case.
    fn marker(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Tip => "tip",
            Self::Important => "important",
            Self::Warning => "warning",
            Self::Caution => "caution",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Note => "备注",
            Self::Tip => "提示",
            Self::Important => "重要",
            Self::Warning => "警告",
            Self::Caution => "注意",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Note => IconName::Info,
            Self::Tip => IconName::Lightbulb,
            Self::Important => IconName::MessageSquareWarning,
            Self::Warning => IconName::TriangleAlert,
            Self::Caution => IconName::OctagonAlert,
        }
    }

    fn color(self, cx: &App) -> Hsla {
        let theme = cx.theme();
        match self {
            Self::Note => theme.blue,
            Self::Tip => theme.green,
            Self::Important => theme.magenta,
            Self::Warning => theme.yellow,
            Self::Caution => theme.red,
        }
    }
}

/// Registers the five alert kinds as block surfaces.
pub(super) fn register(mut extensions: MarkdownExtensions) -> MarkdownExtensions {
    for kind in AlertKind::ALL {
        extensions = extensions.block_surface(kind.marker(), move |_, cx| {
            let color = kind.color(cx);
            v_flex()
                .pl_4()
                .pr_3()
                .py_2()
                .border_l_4()
                .border_color(color)
                .bg(color.opacity(0.06))
                .rounded_r(px(6.))
                .child(
                    h_flex()
                        .gap_2()
                        .pb_2()
                        .text_color(color)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(Icon::new(kind.icon()).small())
                        .child(kind.label()),
                )
        });
    }
    extensions
}
