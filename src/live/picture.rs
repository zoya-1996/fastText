//! A picture that is a block by itself, in the live view.
//!
//! Text is edited where it is pressed: its source is near enough to how it
//! reads. A picture's source is nothing like the picture, and a press on
//! one that put a line of code in its place would take away the very thing
//! that was pressed. So a picture is a thing to be picked up: a press
//! selects it, which shows a handle to drag it wider or narrower by; a
//! second press, as a double click, opens its source like any block.
//!
//! A width given this way is written into the document, see
//! [`markdown::PictureBlock`].

use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, tooltip::Tooltip};
use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

use super::{Block, Caret, LiveEditor, LiveEvent};
use crate::{
    markdown::{self, PictureBlock, TextEdit},
    pictures,
};

/// The narrowest a picture can be dragged.
const MIN_WIDTH: Pixels = px(48.);
/// How large the dot at the picture's corner is, and how large the square
/// around it that takes hold of it.
const HANDLE: Pixels = px(14.);
const HANDLE_REACH: Pixels = px(32.);
/// How large the box is that stands for a picture that cannot be shown.
const MISSING: (Pixels, Pixels) = (px(280.), px(64.));
/// The sizes offered on a selected picture, each as a part of the width of
/// the page.
const PRESETS: [(&str, &str, f32); 3] = [
    ("picture-quarter", "25%", 0.25),
    ("picture-half", "50%", 0.5),
    ("picture-three-quarters", "75%", 0.75),
];

/// A picture being dragged wider or narrower.
#[derive(Debug, Clone, Copy)]
pub(super) struct PictureDrag {
    /// Where the picture's left edge is, which stays put, and how wide the
    /// picture was when the drag began.
    left: Pixels,
    width_then: Pixels,
    /// How wide it is now.
    pub width: Pixels,
}

/// What is being dragged when the handle of a picture is: GPUI follows a
/// drag by the kind of thing dragged, wherever in the window it goes.
#[derive(Debug, Clone, Copy)]
struct PictureHandle;

impl LiveEditor {
    /// Where the block of the selected picture begins in the document, if a
    /// picture is selected.
    pub fn selected_picture(&self) -> Option<usize> {
        self.picture
    }

    /// The selected picture as the document has it.
    pub fn selected_picture_block(&self) -> Option<&PictureBlock> {
        self.selected_picture_row()
            .and_then(|block| block.picture.as_ref())
    }

    fn selected_picture_row(&self) -> Option<&Block> {
        let at = self.picture?;
        self.blocks
            .iter()
            .find(|block| block.range.start == at && block.picture.is_some())
    }

    /// Where the selected picture was last drawn.
    pub fn picture_frame(&self) -> Option<Bounds<Pixels>> {
        self.picture.and(self.picture_frame.get())
    }

    /// Selects the picture in the block called `id`. A block open as source
    /// is closed first, as by a press anywhere outside it.
    pub(super) fn select_picture(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self
            .blocks
            .iter()
            .find(|block| block.id == id)
            .map(|block| block.range.start)
        else {
            return;
        };
        let rows_before = self.rows_before(cx);
        // Closing the region may move the picture.
        let at = self.settle_region(at, window, cx);
        self.show_region(None, Caret::Start, rows_before, window, cx);
        self.picture = Some(at);
        self.picture_drag = None;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// Selects the picture whose block holds `offset` of the document, as
    /// a press on it does. Answers whether there is one.
    pub fn select_picture_at(
        &mut self,
        offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = self
            .blocks
            .iter()
            .find(|block| block.picture.is_some() && block.range.contains(&offset))
            .map(|block| block.id);
        match id {
            Some(id) => {
                self.select_picture(id, window, cx);
                true
            }
            None => false,
        }
    }

    /// Lets go of the picture selected.
    pub fn deselect_picture(&mut self, cx: &mut Context<Self>) {
        if self.picture.take().is_some() {
            self.picture_drag = None;
            self.picture_frame.set(None);
            cx.notify();
        }
    }

    /// Shows the selected picture `width` wide, or with `None` as wide as
    /// it is, and writes that into the document. It stays selected.
    pub fn set_picture_width(
        &mut self,
        width: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((range, picture)) = self
            .selected_picture_row()
            .and_then(|block| Some((block.range.clone(), block.picture.clone()?)))
        else {
            return;
        };
        if picture.width == width {
            return;
        }
        let at = range.start;
        let rows_before = self.rows_before(cx);
        self.document.update(cx, |document, cx| {
            document.apply_edit(
                TextEdit {
                    range,
                    replacement: picture.with_width(width).to_markdown(),
                    selection: at..at,
                },
                window,
                cx,
            );
            document.seal_history(cx);
        });
        self.show_region(None, Caret::Start, rows_before, window, cx);
        self.picture = Some(at);
        cx.notify();
    }

    /// Opens the source of the selected picture, as a double click on it
    /// does.
    pub fn edit_selected_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(at) = self.picture.take() {
            self.picture_drag = None;
            self.edit_at(at, Caret::End, window, cx);
        }
    }

    /// Takes the selected picture out of the document.
    pub fn delete_selected_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(range) = self.selected_picture_row().map(|block| block.range.clone()) else {
            return;
        };
        let rows_before = self.rows_before(cx);
        self.picture = None;
        self.picture_drag = None;
        self.document.update(cx, |document, cx| {
            let text = document.text(cx);
            // The blank line that set it apart goes with it.
            let mut end = range.end;
            let rest = &text[end..];
            end += rest.len() - rest.trim_start_matches('\n').len();
            document.apply_edit(
                TextEdit {
                    range: range.start..end.max(range.end),
                    replacement: String::new(),
                    selection: range.start..range.start,
                },
                window,
                cx,
            );
            document.seal_history(cx);
        });
        self.show_region(None, Caret::Start, rows_before, window, cx);
        cx.notify();
    }

    /// A key pressed while a picture is selected. Answers whether it was
    /// one for the picture.
    pub(super) fn on_picture_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.picture.is_none() || self.region.is_some() {
            return false;
        }
        let modifiers = event.keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt {
            return false;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.deselect_picture(cx),
            "enter" => self.edit_selected_picture(window, cx),
            "backspace" | "delete" => self.delete_selected_picture(window, cx),
            _ => return false,
        }
        true
    }

    /// Whether `position` is on one of the controls drawn over the selected
    /// picture, which then has the press and not the block.
    pub(super) fn on_picture_control(&self, position: Point<Pixels>) -> bool {
        self.picture_controls
            .borrow()
            .iter()
            .any(|bounds| bounds.contains(&position))
    }

    fn picture_control_area(&self) -> impl IntoElement + use<> {
        let controls = self.picture_controls.clone();
        canvas(
            move |bounds, _, _| controls.borrow_mut().push(bounds),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    /// The handle is at `position` now: the picture is as wide as from its
    /// left edge to there.
    fn drag_picture(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(frame) = self.picture_frame.get() else {
            return;
        };
        let widest = self.picture_room();
        let drag = self.picture_drag.get_or_insert(PictureDrag {
            left: frame.left(),
            width_then: frame.size.width,
            width: frame.size.width,
        });
        drag.width = (position.x - drag.left)
            .max(MIN_WIDTH)
            .min(widest.max(MIN_WIDTH));
        cx.notify();
    }

    fn end_picture_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(drag) = self.picture_drag.take() {
            // A press on the handle that did not move it changes nothing.
            if (drag.width - drag.width_then).abs() >= px(1.) {
                let width = f32::from(drag.width).round() as u32;
                self.set_picture_width(Some(width), window, cx);
            }
            cx.notify();
        }
    }

    /// How wide the page is: the widest a picture is shown.
    fn picture_room(&self) -> Pixels {
        (self.list.viewport_bounds().size.width - self.options.margin * 2.).max(MIN_WIDTH)
    }

    /// A block that is a picture, drawn by this view itself: with a frame
    /// and a handle when it is selected.
    pub(super) fn render_picture(
        &self,
        block: &Block,
        picture: &PictureBlock,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (marked, surface, ink) = (theme.primary, theme.popover, theme.popover_foreground);
        let radius = theme.radius;
        let selected = self.picture == Some(block.range.start);
        let drag = self.picture_drag.filter(|_| selected);
        let width = drag
            .map(|drag| drag.width)
            .or(picture.width.map(|width| px(width as f32)));
        let Some(images) = self.images.as_ref() else {
            return div().into_any_element();
        };
        let source = images(&SharedUri::from(picture.address.clone()));
        // A picture that cannot be shown still takes up room: something to
        // see, to pick up, and to open the source of and put right.
        let missing = {
            let (muted, well) = (theme.muted_foreground, theme.secondary);
            let address = picture.address.clone();
            move || {
                h_flex()
                    .w(MISSING.0)
                    .h(MISSING.1)
                    .px_3()
                    .gap_2()
                    .rounded(radius)
                    .bg(well)
                    .text_color(muted)
                    .text_xs()
                    .child(Icon::new(IconName::ImageOff).small())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("图片没有找到：{address}")),
                    )
                    .into_any_element()
            }
        };
        let image = img(source)
            .max_w_full()
            .rounded(radius)
            .when_some(width, |image, width| image.w(width))
            .with_fallback(missing);
        // What is offered on the picture is what there is room for on it:
        // nothing may reach over its edge onto the rows around it.
        let room = self
            .picture_frame
            .get()
            .filter(|_| selected)
            .map_or(px(0.), |frame| frame.size.width);
        let (room_for_sizes, room_for_chips) = (room >= px(370.), room >= px(180.));
        // A picture on the network has no file here to throw away.
        let has_a_file = !markdown::is_web_address(&picture.address);

        let chip = |id: &'static str, label: &'static str| {
            h_flex()
                .id(id)
                .h(px(24.))
                .px_2()
                .rounded(radius)
                .bg(surface)
                .text_color(ink)
                .text_xs()
                .shadow_sm()
                .cursor_pointer()
                .child(label)
                .child(self.picture_control_area())
        };
        let frame =
            div()
                .relative()
                .flex_none()
                .max_w_full()
                .child(image)
                .when(selected, |frame| {
                    let recorded = self.picture_frame.clone();
                    frame
                        // Where it is, for the drag to start from.
                        .child(
                            canvas(
                                move |bounds, window, _| {
                                    // Drawn again where it has another
                                    // size than was reckoned with.
                                    if recorded.replace(Some(bounds)).map(|was| was.size)
                                        != Some(bounds.size)
                                    {
                                        window.refresh();
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                        // A ring just outside the picture, so that none of it
                        // is covered.
                        .child(
                            div()
                                .absolute()
                                .inset(px(-3.))
                                .rounded(radius + px(3.))
                                .border_2()
                                .border_color(marked),
                        )
                        .child(
                            h_flex()
                                .absolute()
                                .top_2()
                                .right_2()
                                .gap_1()
                                // Sizes a press away: a part of the page's
                                // width, for when dragging is too fine.
                                .when(drag.is_none() && room_for_sizes, |chips| {
                                    chips.children(PRESETS.map(|(id, label, part)| {
                                        chip(id, label).on_click(cx.listener(
                                            move |this, _, window, cx| {
                                                let width = f32::from(this.picture_room()) * part;
                                                this.set_picture_width(
                                                    Some(width.round() as u32),
                                                    window,
                                                    cx,
                                                );
                                            },
                                        ))
                                    }))
                                })
                                .when(
                                    picture.width.is_some() && drag.is_none() && room_for_chips,
                                    |chips| {
                                        chips.child(chip("picture-natural", "原始大小").on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.set_picture_width(None, window, cx);
                                            }),
                                        ))
                                    },
                                )
                                .when(drag.is_none() && room_for_chips, |chips| {
                                    chips.child(chip("picture-source", "源码").on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.edit_selected_picture(window, cx)
                                        }),
                                    ))
                                })
                                // The file itself, which taking the picture
                                // out of the document leaves where it is.
                                .when(has_a_file && drag.is_none() && room_for_chips, |chips| {
                                    chips.child(
                                        chip("picture-trash", "")
                                            .child(Icon::new(IconName::Trash).xsmall())
                                            .tooltip(|window, cx| {
                                                Tooltip::new(format!(
                                                    "把图片文件移到{}",
                                                    pictures::TRASH_NAME
                                                ))
                                                .build(window, cx)
                                            })
                                            .on_click(cx.listener(|_, _, _, cx| {
                                                cx.emit(LiveEvent::TrashPicture)
                                            })),
                                    )
                                }),
                        )
                        // How wide, while it is being dragged.
                        .when_some(drag, |frame, drag| {
                            frame.child(
                                h_flex()
                                    .absolute()
                                    .left_2()
                                    .bottom_2()
                                    .h(px(22.))
                                    .px_2()
                                    .rounded(radius)
                                    .bg(surface)
                                    .text_color(ink)
                                    .text_xs()
                                    .shadow_sm()
                                    .child(format!("{:.0} 像素宽", f32::from(drag.width))),
                            )
                        })
                        .child(
                            // The dot is small, to cover little of the
                            // picture; what takes hold of it is the larger
                            // square around it. A hand does not land on a
                            // dot: with only the dot to press, a press a
                            // pixel off was a press on the picture, and
                            // nothing was dragged.
                            div()
                                .id("picture-handle")
                                .absolute()
                                .right(-HANDLE_REACH / 2.)
                                .bottom(-HANDLE_REACH / 2.)
                                .size(HANDLE_REACH)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::ResizeUpLeftDownRight)
                                .child(
                                    div()
                                        .size(HANDLE)
                                        .rounded_full()
                                        .bg(surface)
                                        .border_2()
                                        .border_color(marked),
                                )
                                .child(self.picture_control_area())
                                // Dragged the way the kit's sliders are:
                                // GPUI starts the drag once the pointer
                                // moves with the button down, and tells of
                                // every move after that, wherever in the
                                // window the pointer is.
                                .on_drag(PictureHandle, |_, _, _, cx| cx.new(|_| Empty))
                                .on_drag_move(cx.listener(
                                    |this, event: &DragMoveEvent<PictureHandle>, _, cx| {
                                        this.drag_picture(event.event.position, cx);
                                    },
                                ))
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        this.end_picture_drag(window, cx);
                                    }),
                                )
                                .on_mouse_up_out(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        this.end_picture_drag(window, cx);
                                    }),
                                ),
                        )
                });
        // In a row of its own, so that the frame is as wide as the picture
        // and no wider.
        h_flex()
            .items_start()
            .pb(self.options.font_size)
            .child(frame)
            .into_any_element()
    }
}
