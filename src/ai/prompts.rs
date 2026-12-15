//! What the app itself says to the model: its standing instructions, and
//! the wording of the things it offers to do with a piece of text.

/// What the model is told before any conversation.
pub const SYSTEM_PROMPT: &str = "你是 Markdown 写作应用 fastText 里的助手。\
用户会把正在写的文档，或者其中选中的一段，连同一个要求交给你。\
直接给出结果，不要寒暄，也不要复述要求。回答用 Markdown 书写。\
默认用简体中文回答；用户用别的语言提问时，用那种语言回答。";

/// What the user asks to have done with a piece of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Explain,
    Summarize,
    Translate,
    /// A question of the user's own.
    Ask,
}

impl Task {
    /// The ones the app words by itself, in the order they are offered.
    pub const READY_MADE: [Task; 3] = [Task::Explain, Task::Summarize, Task::Translate];

    /// What the task is called where it is offered.
    pub fn label(self) -> &'static str {
        match self {
            Task::Explain => "解释",
            Task::Summarize => "总结",
            Task::Translate => "翻译",
            Task::Ask => "提问",
        }
    }

    /// What the model is asked to do with the text.
    fn instruction(self, whole: bool) -> &'static str {
        match (self, whole) {
            (Task::Explain, false) => {
                "解释下面这段文字：它在说什么，其中不容易懂的词和概念是什么意思。"
            }
            (Task::Explain, true) => {
                "解释下面这篇文档：它在讲什么，其中不容易懂的词和概念是什么意思。"
            }
            (Task::Summarize, false) => {
                "总结下面这段文字：先用一两句话说出要点，内容多的话再分点列出。"
            }
            (Task::Summarize, true) => {
                "总结下面这篇文档：先用一两句话说出要点，再分点列出主要内容。"
            }
            (Task::Translate, _) => {
                "翻译下面的内容：原文是中文就译成英文，否则译成简体中文。\
                 保留原有的 Markdown 格式，只给出译文。"
            }
            (Task::Ask, _) => "",
        }
    }
}

/// The text a request is about: what is selected, or the whole document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excerpt {
    pub text: String,
    /// Whether it is the whole document, not a selection from it.
    pub whole: bool,
    /// What the document is called.
    pub title: String,
}

impl Excerpt {
    /// What it is, in a few words, with how long it is: the user is shown
    /// this before anything is sent.
    pub fn summary(&self) -> String {
        let length = self.text.chars().count();
        if self.whole {
            format!("全文“{}”· {length} 字", self.title)
        } else {
            format!("选中的 {length} 字")
        }
    }

    /// The text between marks that tell the model where it begins and ends,
    /// whatever it contains.
    fn quoted(&self) -> String {
        if self.whole {
            format!(
                "<文档 标题=\"{}\">\n{}\n</文档>",
                self.title.replace('"', "'"),
                self.text
            )
        } else {
            format!("<选中的文字>\n{}\n</选中的文字>", self.text)
        }
    }
}

/// The message that asks the model for `task`. For [`Task::Ask`] it is the
/// `question`; `excerpt` goes with it where there is one.
pub fn user_message(task: Task, question: &str, excerpt: Option<&Excerpt>) -> String {
    let whole = excerpt.is_some_and(|excerpt| excerpt.whole);
    let asked = match task {
        Task::Ask => question.trim(),
        _ => task.instruction(whole),
    };
    match excerpt {
        Some(excerpt) => format!("{asked}\n\n{}", excerpt.quoted()),
        None => asked.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selection(text: &str) -> Excerpt {
        Excerpt {
            text: text.to_string(),
            whole: false,
            title: "笔记.md".into(),
        }
    }

    #[test]
    fn a_ready_made_task_names_what_it_is_about() {
        let message = user_message(Task::Explain, "", Some(&selection("熵增")));
        assert!(message.starts_with("解释下面这段文字"));
        assert!(message.ends_with("<选中的文字>\n熵增\n</选中的文字>"));

        let document = Excerpt {
            text: "# 标题\n\n正文".into(),
            whole: true,
            title: "他说\"好\".md".into(),
        };
        let message = user_message(Task::Summarize, "", Some(&document));
        assert!(message.starts_with("总结下面这篇文档"));
        // A quote in the title does not end the mark it is written in.
        assert!(message.ends_with("<文档 标题=\"他说'好'.md\">\n# 标题\n\n正文\n</文档>"));
    }

    #[test]
    fn a_question_goes_as_typed_with_or_without_the_text() {
        assert_eq!(
            user_message(Task::Ask, "  这是什么？\n", None),
            "这是什么？"
        );
        assert_eq!(
            user_message(Task::Ask, "这是什么？", Some(&selection("熵"))),
            "这是什么？\n\n<选中的文字>\n熵\n</选中的文字>"
        );
    }

    #[test]
    fn what_is_sent_is_summed_up_by_its_length_in_characters() {
        assert_eq!(selection("熵增 ab").summary(), "选中的 5 字");
        let document = Excerpt {
            text: "一二三".into(),
            whole: true,
            title: "笔记.md".into(),
        };
        assert_eq!(document.summary(), "全文“笔记.md”· 3 字");
    }

    #[test]
    fn every_ready_made_task_has_a_name_and_an_instruction() {
        for task in Task::READY_MADE {
            assert!(!task.label().is_empty());
            assert!(!task.instruction(true).is_empty());
            assert!(!task.instruction(false).is_empty());
        }
    }
}
