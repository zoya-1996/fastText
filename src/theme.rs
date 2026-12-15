//! The app's own light and dark themes, and which of them is showing.

use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode, ThemeRegistry};
use gpui_kit::*;

use crate::settings::{Appearance, Settings};

/// Colors for the window chrome, the preview and syntax highlighting.
const THEMES: &str = include_str!("../assets/themes/fasttext.json");
const LIGHT_THEME: &str = "fastText Light";
const DARK_THEME: &str = "fastText Dark";

/// Installs the themes and applies the remembered appearance.
pub fn init(cx: &mut App) {
    let registry = ThemeRegistry::global_mut(cx);
    if let Err(error) = registry.load_themes_from_str(THEMES) {
        // The bundled file is checked by a test; the default themes still work.
        eprintln!("fastText: 无法载入主题：{error:#}");
    }
    let light = registry.themes().get(LIGHT_THEME).cloned();
    let dark = registry.themes().get(DARK_THEME).cloned();
    Theme::update(cx, |theme| {
        if let Some(light) = light {
            theme.light_theme = light;
        }
        if let Some(dark) = dark {
            theme.dark_theme = dark;
        }
    });
    apply(Settings::load().appearance, None, cx);
}

/// Follows the system in `window`, for as long as the user has not pinned
/// an appearance.
pub fn follow_system(window: &mut Window, cx: &mut App) {
    apply(Settings::load().appearance, Some(window), cx);
    window
        .observe_window_appearance(|window, cx| {
            if Settings::load().appearance == Appearance::System {
                Theme::sync_system_appearance(Some(window), cx);
            }
        })
        .detach();
}

/// Switches the appearance and remembers the choice.
pub fn set_appearance(appearance: Appearance, cx: &mut App) {
    Settings {
        appearance,
        ..Settings::load()
    }
    .save();
    apply(appearance, None, cx);
}

/// Switches between the light and the dark theme, whichever the window
/// shows now, and pins the choice.
pub fn toggle(cx: &mut App) {
    let appearance = if cx.theme().is_dark() {
        Appearance::Light
    } else {
        Appearance::Dark
    };
    set_appearance(appearance, cx);
}

fn apply(appearance: Appearance, window: Option<&mut Window>, cx: &mut App) {
    match appearance {
        Appearance::System => Theme::sync_system_appearance(window, cx),
        Appearance::Light => Theme::change(ThemeMode::Light, window, cx),
        Appearance::Dark => Theme::change(ThemeMode::Dark, window, cx),
    }
}

#[cfg(test)]
mod tests {
    // `super::*` also carries GPUI's `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn bundled_themes_parse_and_cover_both_modes() {
        let themes: serde_json::Value = serde_json::from_str(THEMES).unwrap();
        let names: Vec<_> = themes["themes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|theme| {
                (
                    theme["name"].as_str().unwrap(),
                    theme["mode"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(names, [(LIGHT_THEME, "light"), (DARK_THEME, "dark")]);
    }
}
