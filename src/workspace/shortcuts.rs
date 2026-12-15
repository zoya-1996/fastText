//! The keys of commands, changed from the settings.
//!
//! A command is given a key by pressing it: its key in the list is pressed,
//! and the next keys go to it instead of doing what they are bound to. The
//! keys the user gave are remembered apart from the ones commands come
//! with, so that a command they left alone follows the app's own key should
//! that change.

use std::collections::BTreeMap;

use gpui_kit::*;

use super::Workspace;
use crate::{
    actions::{self, Command},
    settings::Settings,
};

pub(super) struct Shortcuts {
    /// The keys the user gave commands; see [`Settings::keys`].
    pub own: BTreeMap<String, String>,
    /// The command being given a key: the next key pressed is it.
    pub recording: Option<&'static str>,
    /// Why the key last pressed for a command could not be its key.
    pub trouble: Option<(&'static str, String)>,
    /// Hears the keys pressed while one is being given, before they do what
    /// they are bound to.
    _keys: Subscription,
}

impl Shortcuts {
    pub fn new(settings: &Settings, cx: &mut Context<Workspace>) -> Self {
        let workspace = cx.weak_entity();
        let _keys = cx.intercept_keystrokes(move |event, _, cx| {
            let keystroke = event.keystroke.clone();
            let taken = workspace
                .update(cx, |this, cx| this.take_key(keystroke, cx))
                .unwrap_or(false);
            if taken {
                cx.stop_propagation();
            }
        });
        Self {
            own: settings.keys.clone(),
            recording: None,
            trouble: None,
            _keys,
        }
    }

    /// Stops waiting for a key, as when the list goes out of sight.
    pub fn stop_recording(&mut self) {
        self.recording = None;
        self.trouble = None;
    }
}

/// Keys that are held with others and are no key of their own.
const MODIFIER_KEYS: [&str; 7] = ["shift", "control", "ctrl", "alt", "cmd", "platform", "fn"];

impl Workspace {
    /// The key `command` has now, written as the settings write keys; empty
    /// for none.
    pub fn command_key<'a>(&'a self, command: &'a Command) -> &'a str {
        actions::key_of(command, &self.shortcuts.own)
    }

    /// Whether the user gave the command a key other than the one it comes
    /// with.
    pub fn has_own_key(&self, command: &Command) -> bool {
        self.shortcuts.own.contains_key(command.id)
    }

    /// The command waiting for its key to be pressed, if one is.
    pub fn recording_key_for(&self) -> Option<&'static str> {
        self.shortcuts.recording
    }

    /// Why the key last pressed for a command could not be its key.
    pub fn key_trouble(&self) -> Option<(&'static str, &str)> {
        self.shortcuts
            .trouble
            .as_ref()
            .map(|(id, why)| (*id, why.as_str()))
    }

    /// Waits for the key of `command` to be pressed, or stops waiting if it
    /// was the one waited for.
    pub fn record_key_for(&mut self, command: &'static Command, cx: &mut Context<Self>) {
        let already = self.shortcuts.recording == Some(command.id);
        self.shortcuts.stop_recording();
        if !already {
            self.shortcuts.recording = Some(command.id);
        }
        cx.notify();
    }

    /// A key pressed while a command waits for one. Answers whether it was
    /// taken, which keeps it from doing what it is bound to.
    fn take_key(&mut self, keystroke: Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(command) = self.shortcuts.recording.and_then(actions::command) else {
            return false;
        };
        let key = keystroke.key.as_str();
        if key.is_empty() || MODIFIER_KEYS.contains(&key) {
            return true;
        }
        let modifiers = keystroke.modifiers;
        let chorded = modifiers.platform || modifiers.control || modifiers.alt;
        let trouble = if !chorded && !modifiers.shift && key == "escape" {
            self.shortcuts.stop_recording();
            cx.notify();
            return true;
        } else if !chorded && !modifiers.shift && (key == "backspace" || key == "delete") {
            // No key at all.
            self.set_command_key(command.id, "", cx).err()
        } else if !chorded && !is_function_key(key) {
            // A key by itself is a letter to type.
            Some("要和 ⌘、⌃ 或 ⌥ 一起按，才能当快捷键".to_string())
        } else {
            let written = keystroke.unparse(cx.platform_info().os);
            self.set_command_key(command.id, &written, cx).err()
        };
        match trouble {
            Some(why) => self.shortcuts.trouble = Some((command.id, why)),
            None => self.shortcuts.stop_recording(),
        }
        cx.notify();
        true
    }

    /// Gives the command the settings call `id` the key `key`, or with an
    /// empty one none, and remembers it. Refused, with why, where the key is
    /// another command's or one the editor keeps.
    pub fn set_command_key(
        &mut self,
        id: &str,
        key: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let command = actions::command(id).ok_or_else(|| format!("没有“{id}”这个命令"))?;
        if !key.is_empty()
            && let Some(why) = actions::trouble_with(key, command, &self.shortcuts.own, cx)
        {
            return Err(why);
        }
        let from = self.command_key(command).to_string();
        actions::rebind(command, &from, key, cx);
        if key == command.key {
            self.shortcuts.own.remove(command.id);
        } else {
            self.shortcuts
                .own
                .insert(command.id.to_string(), key.to_string());
        }
        self.remember_keys(cx);
        Ok(())
    }

    /// Gives the command back the key it comes with.
    pub fn reset_command_key(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let command = actions::command(id).ok_or_else(|| format!("没有“{id}”这个命令"))?;
        self.set_command_key(id, command.key, cx)
    }

    /// Gives every command back the key it comes with.
    pub fn reset_all_keys(&mut self, cx: &mut Context<Self>) {
        let own = std::mem::take(&mut self.shortcuts.own);
        // All of the user's keys are let go before any of the app's come
        // back: one command may hold the key another comes with.
        let changed: Vec<_> = own
            .iter()
            .filter_map(|(id, key)| actions::command(id).map(|command| (command, key)))
            .collect();
        for (command, key) in &changed {
            actions::rebind(command, key, "", cx);
        }
        for (command, _) in &changed {
            actions::rebind(command, "", command.key, cx);
        }
        self.shortcuts.stop_recording();
        self.remember_keys(cx);
    }

    fn remember_keys(&mut self, cx: &mut Context<Self>) {
        Settings {
            keys: self.shortcuts.own.clone(),
            ..Settings::load()
        }
        .save();
        // The menu bar shows the keys beside its items.
        crate::menus::refresh(cx);
        cx.notify();
    }
}

fn is_function_key(key: &str) -> bool {
    key.strip_prefix('f')
        .and_then(|number| number.parse::<u8>().ok())
        .is_some_and(|number| (1..=24).contains(&number))
}
