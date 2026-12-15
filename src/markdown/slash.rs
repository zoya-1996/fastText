//! The commands a slash at the start of a line offers, and telling when one
//! is being typed.

use std::ops::Range;

/// The characters that start a command. The slash key types `、` while a
/// Chinese input method is on, and `／` in full width.
pub const SLASH_TRIGGERS: [char; 3] = ['/', '、', '／'];

/// Something a slash at the start of a line can turn into.
#[derive(Debug, PartialEq, Eq)]
pub struct SlashCommand {
    pub label: &'static str,
    /// What it writes, as a reminder of the Markdown behind it.
    pub hint: &'static str,
    /// Other names it is found by, in lower case.
    keywords: &'static [&'static str],
    /// The text that takes the place of what was typed.
    pub text: &'static str,
    /// Where in `text` the caret goes.
    pub caret: usize,
}

const fn command(
    label: &'static str,
    hint: &'static str,
    keywords: &'static [&'static str],
    text: &'static str,
) -> SlashCommand {
    SlashCommand {
        label,
        hint,
        keywords,
        text,
        caret: text.len(),
    }
}

/// Like [`command`], with the caret left inside the text, `caret` bytes in.
const fn command_around(
    label: &'static str,
    hint: &'static str,
    keywords: &'static [&'static str],
    text: &'static str,
    caret: usize,
) -> SlashCommand {
    SlashCommand {
        label,
        hint,
        keywords,
        text,
        caret,
    }
}

const TABLE: &str = "| 列 1 | 列 2 |\n| --- | --- |\n|  |  |";

/// The commands, in the order they are offered: the ones a document is
/// made of first, headings, lists, code, quotes, rules and links, and then
/// the rest.
pub const SLASH_COMMANDS: [SlashCommand; 13] = [
    command(
        "一级标题",
        "#",
        &["h1", "heading", "title", "bt", "biaoti"],
        "# ",
    ),
    command("二级标题", "##", &["h2", "heading", "bt", "biaoti"], "## "),
    command(
        "三级标题",
        "###",
        &["h3", "heading", "bt", "biaoti"],
        "### ",
    ),
    command(
        "有序列表",
        "1.",
        &["ol", "list", "number", "lb", "liebiao"],
        "1. ",
    ),
    command(
        "无序列表",
        "-",
        &["ul", "list", "bullet", "lb", "liebiao"],
        "- ",
    ),
    command_around("代码块", "```", &["code", "dm", "daima"], "```\n\n```", 4),
    command("引用", ">", &["quote", "yy", "yinyong"], "> "),
    command(
        "分隔线",
        "---",
        &["hr", "line", "divider", "fgx", "fengexian"],
        "---",
    ),
    command_around(
        "链接",
        "[ ](…)",
        &["link", "url", "lj", "lianjie"],
        "[](https://)",
        1,
    ),
    command(
        "任务列表",
        "- [ ]",
        &["todo", "task", "check", "rw", "renwu"],
        "- [ ] ",
    ),
    command("表格", "| |", &["table", "bg", "biaoge"], TABLE),
    command_around(
        "图片",
        "![ ](…)",
        &["image", "img", "tp", "tupian"],
        "![]()",
        4,
    ),
    command_around(
        "公式",
        "$$",
        &["math", "latex", "gs", "gongshi"],
        "$$\n\n$$",
        3,
    ),
];

/// The command being typed at `offset` of `text`, if one is: the range it
/// takes up, from its slash to `offset`, and what was typed after the slash.
///
/// A command starts its line, after indentation at most, and has no space in
/// it: a slash anywhere else is a slash.
pub fn slash_query(text: &str, offset: usize) -> Option<(Range<usize>, &str)> {
    let before = text.get(..offset)?;
    let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
    let line = &before[line_start..];
    let typed = line.trim_start();
    let trigger = typed
        .chars()
        .next()
        .filter(|c| SLASH_TRIGGERS.contains(c))?;
    let query = &typed[trigger.len_utf8()..];
    if query.contains(char::is_whitespace) {
        return None;
    }
    Some((offset - typed.len()..offset, query))
}

/// The commands `query` finds: all of them for an empty one, otherwise those
/// whose label holds it or that have a keyword starting with it.
pub fn matching_commands(query: &str) -> Vec<&'static SlashCommand> {
    let query = query.to_lowercase();
    SLASH_COMMANDS
        .iter()
        .filter(|command| {
            query.is_empty()
                || command.label.contains(query.as_str())
                || command
                    .keywords
                    .iter()
                    .any(|keyword| keyword.starts_with(query.as_str()))
        })
        .collect()
}

/// The command that writes exactly `text`, if there is one.
pub fn command_writing(text: &str) -> Option<&'static SlashCommand> {
    SLASH_COMMANDS.iter().find(|command| command.text == text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(query: &str) -> Vec<&'static str> {
        matching_commands(query)
            .into_iter()
            .map(|command| command.label)
            .collect()
    }

    #[test]
    fn a_slash_that_starts_its_line_is_a_command() {
        assert_eq!(slash_query("/", 1), Some((0..1, "")));
        assert_eq!(slash_query("/tab", 4), Some((0..4, "tab")));
        // On a later line, and after indentation.
        let text = "第一行\n  /标题";
        assert_eq!(
            slash_query(text, text.len()),
            Some((text.find('/').unwrap()..text.len(), "标题"))
        );
        // The caret may be in the middle of what was typed.
        assert_eq!(slash_query("/table", 3), Some((0..3, "ta")));
    }

    #[test]
    fn the_keys_of_a_chinese_input_method_start_one_too() {
        assert_eq!(slash_query("、", "、".len()), Some((0.."、".len(), "")));
        let text = "／代码";
        assert_eq!(slash_query(text, text.len()), Some((0..text.len(), "代码")));
    }

    #[test]
    fn a_slash_elsewhere_is_only_a_slash() {
        assert_eq!(slash_query("and/or", 4), None);
        assert_eq!(slash_query("2026/11/27", 5), None);
        assert_eq!(slash_query("1、第一条", "1、".len()), None);
        // A space ends the command.
        assert_eq!(slash_query("/ 之后", "/ 之".len()), None);
        assert_eq!(slash_query("", 0), None);
        // An offset inside a character finds nothing rather than panicking.
        assert_eq!(slash_query("、", 1), None);
    }

    #[test]
    fn commands_are_found_by_label_and_by_keyword() {
        assert_eq!(labels("").len(), SLASH_COMMANDS.len());
        assert_eq!(labels("标题"), ["一级标题", "二级标题", "三级标题"]);
        assert_eq!(labels("h2"), ["二级标题"]);
        assert_eq!(labels("TAB"), ["表格"]);
        assert_eq!(labels("list"), ["有序列表", "无序列表"]);
        assert_eq!(labels("代码"), ["代码块"]);
        assert!(labels("没有这个").is_empty());
    }

    #[test]
    fn every_command_leaves_the_caret_inside_its_text() {
        for command in &SLASH_COMMANDS {
            assert!(command.caret <= command.text.len(), "{}", command.label);
            assert!(
                command.text.is_char_boundary(command.caret),
                "{}",
                command.label
            );
            assert_eq!(command_writing(command.text), Some(command));
        }
        // A code block is typed between its fences.
        let code = command_writing("```\n\n```").unwrap();
        assert_eq!(&code.text[..code.caret], "```\n");
    }
}
