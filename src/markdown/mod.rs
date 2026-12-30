//! Markdown source analysis and editing that needs no UI.
//!
//! Everything here works on plain `&str` and byte offsets, so it can be unit
//! tested without a window and run off the main thread.

mod blank;
mod blocks;
mod find;
mod format;
mod history;
mod inline;
mod link;
mod merge;
mod outline;
mod picture;
mod region;
mod scan;
mod search;
mod slash;
mod stats;
mod table;

pub use blank::{
    Rooms, Spaced, Stretches, defined_name, is_blank_line_shown, names_referred_to,
    show_blank_lines, show_blank_lines_inside_blocks, stretches,
};
#[cfg(test)]
pub(crate) use blank::{parser_reads, random_documents};
pub use blocks::BlockMap;
pub use find::find_all;
pub use format::{
    ItemLead, ItemMark, LinePrefix, TextEdit, break_paragraph, continue_list, highlight,
    insert_block, insert_pictures, is_web_address, item_lead, link_target_at, opens_item,
    toggle_line_prefix, toggle_tag, toggle_wrap, wrap_link,
};
pub use history::{Change, History};
pub use inline::{Concealed, Inline, InlineKind, InlineSpan, inline_spans, mark_color};
pub use link::{LinkAt, LinkTarget, link_at, links_in};
pub use merge::{Conflict, Merged, Prefer, edit_between, merge, merge_within_lines};
pub use outline::{
    HeadingMark, OutlineHeading, extract_outline, has_subheadings, heading_marks, unfolded,
};
pub use picture::{FoundPicture, PictureBlock, find_pictures, rewrite_pictures};
pub use region::{
    HeadingLead, SourceKind, blank_line_at_end, blank_line_start, blank_lines_at_end,
    completed_above, extra_blank_lines_before, heading_lead, item_begun_at, opens_with_marker,
    settle, settle_keeping_room, source_kind, trim_blank_lines,
};
pub use scan::{for_parser, is_nested_too_deeply, paragraph_at, split_frontmatter};
pub use search::{LineMatch, find_lines};
pub use slash::{
    SLASH_COMMANDS, SLASH_TRIGGERS, SlashCommand, command_writing, matching_commands, slash_query,
};
pub use stats::DocumentStats;
pub use table::{ColumnAlign, Table, TableLayout, cell_source, new_heading, trim_cell};
