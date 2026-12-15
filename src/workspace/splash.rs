//! The startup animation: what plays over the whole window when the app
//! starts, and then clears to show the window.
//!
//! By default it is a sky on which the app's mark and name come out. A user
//! can have a picture of their own instead: still, moving, or a video,
//! which [`crate::video`] plays. No picture is bundled for it.
//!
//! It is never in the way: the window is ready under it all along, any key
//! or press ends it at once, and it can be switched off in the settings.
//! With the system's "reduce motion" on it does not play at all.

use std::{
    ops::RangeInclusive,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use gpui_kit::component::{
    ActiveTheme as _, Icon, WindowExt as _,
    notification::Notification,
    slider::{SliderEvent, SliderState},
};
use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

use super::{Workspace, report_error};
use crate::{backdrop, live::rainbow, settings::Settings, sky, video};

/// How long the animation can be set to play, in seconds.
pub(super) const STARTUP_SECONDS: RangeInclusive<f32> = 2.0..=10.0;

/// The parts of the sky's animation: when each begins and when it has
/// finished, in seconds from the start.
const STARS: (f32, f32) = (0., 1.6);
const MARK: (f32, f32) = (0.1, 0.8);
const NAME: (f32, f32) = (0.45, 1.1);
const LINE: (f32, f32) = (0.85, 1.6);
const HINT: (f32, f32) = (0.8, 1.3);

/// How long a picture takes to come up, and either animation to clear at
/// its end, in seconds.
const COMING: f32 = 0.4;
const CLEARING: f32 = 0.6;

/// How much larger a picture has grown by the end: enough for a still one
/// not to look stuck.
const DRIFT: f32 = 0.04;

/// The size of the app's mark, and the length of the line under its name.
const MARK_SIZE: Pixels = px(44.);
const LINE_WIDTH: Pixels = px(132.);

/// How far a part has come `at` so many seconds, from 0 to 1, slowing into
/// place.
fn progress(at: f32, part: (f32, f32)) -> f32 {
    let linear = ((at - part.0) / (part.1 - part.0)).clamp(0., 1.);
    1. - (1. - linear).powi(3)
}

/// A picture of the user's own to play instead of the sky, with its
/// softened version if that is there.
#[derive(Clone)]
struct Picture {
    sharp: Arc<Path>,
    soft: Option<Arc<Path>>,
}

/// The animation, as a view of its own: what moves in it is redrawn every
/// frame, and the window under it is not.
pub(super) struct Splash {
    focus_handle: FocusHandle,
    /// How long it plays.
    length: Duration,
    picture: Option<Picture>,
    /// What plays the picture, where it is a video.
    video: Option<video::Player>,
    /// Ends the animation when it has played. Started with the first frame
    /// drawn, as the animation itself is: a window that takes a moment to
    /// come up would otherwise be cleared before the animation got there.
    timer: Option<Task<()>>,
}

/// The animation has played, or was ended.
pub(super) struct SplashFinished;

impl EventEmitter<SplashFinished> for Splash {}

impl Splash {
    fn new(length: Duration, picture: Option<Picture>, cx: &mut Context<Self>) -> Self {
        // A video shorter than the animation starts over rather than
        // standing still on its last picture.
        let video = picture
            .as_ref()
            .filter(|picture| video::is_video(&picture.sharp))
            .map(|picture| video::Player::open(picture.sharp.clone(), true));
        Self {
            focus_handle: cx.focus_handle(),
            length,
            picture,
            video,
            timer: None,
        }
    }

    /// Lets go of what the video was showing, when the animation is over.
    fn release(&mut self, window: &mut Window) {
        if let Some(video) = &mut self.video {
            video.release(window);
        }
    }

    fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }
}

fn layer() -> Div {
    div().absolute().top_0().left_0().size_full()
}

/// The sky, with the app's mark and name, `at` so many seconds.
fn sky_frame(at: f32, backdrop: Background, foreground: Hsla, gold: Hsla) -> AnyElement {
    let (mark, name, line) = (progress(at, MARK), progress(at, NAME), progress(at, LINE));
    layer()
        .id("startup-sky")
        .test_support()
        .child(layer().bg(backdrop))
        .child(layer().child(Stars(progress(at, STARS))))
        .child(
            layer()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(14.))
                // The mark turns into place as it comes out.
                .child(
                    div()
                        .size(MARK_SIZE)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(IconName::Sparkle)
                                .size(MARK_SIZE * (0.5 + 0.5 * mark))
                                .text_color(gold.opacity(mark))
                                .rotate(radians((1. - mark) * -1.2)),
                        ),
                )
                // The name rises into place under it.
                .child(
                    div()
                        .relative()
                        .top(px(10.) * (1. - name))
                        .text_size(px(34.))
                        .line_height(px(40.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(foreground.opacity(name))
                        .child("fastText"),
                )
                // And a rainbow is drawn out from its middle.
                .child(
                    div().h(px(3.)).w(LINE_WIDTH).flex().justify_center().child(
                        div()
                            .relative()
                            .h_full()
                            .w(LINE_WIDTH * line)
                            .child(rainbow(0.9)),
                    ),
                ),
        )
        .into_any_element()
}

/// The user's picture, `at` so many seconds of `length`: whole, as the
/// wallpaper is, over its softened version, and growing a little all the
/// while.
fn picture_frame(
    at: f32,
    length: f32,
    picture: &Picture,
    playing: Option<&Option<Arc<RenderImage>>>,
    page: Hsla,
) -> AnyElement {
    let coming = progress(at, (0., COMING));
    // A video moves by itself.
    let grown = if playing.is_some() {
        0.
    } else {
        DRIFT * (at / length).clamp(0., 1.)
    };
    let whole = |picture: Img| {
        picture
            .absolute()
            .top(relative(-grown / 2.))
            .left(relative(-grown / 2.))
            .w(relative(1. + grown))
            .h(relative(1. + grown))
            .object_fit(ObjectFit::Contain)
    };
    let sharp = match playing {
        Some(Some(frame)) => whole(img(frame.clone())).into_any_element(),
        // Its still, until the first picture has been decoded.
        Some(None) => whole(img(backdrop::still_path(&picture.sharp))).into_any_element(),
        // Named, or a moving picture would stay at its first frame; see
        // `Workspace::render_backdrop`.
        None => whole(img(picture.sharp.clone()))
            .id("startup-picture-frames")
            .into_any_element(),
    };
    layer()
        .id("startup-picture")
        .test_support()
        // The window is not seen through a picture that has gaps.
        .child(layer().bg(page))
        .child(
            layer()
                .opacity(coming)
                .overflow_hidden()
                .when_some(picture.soft.clone(), |this, soft| {
                    this.child(
                        img(soft)
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    )
                })
                .child(sharp),
        )
        .into_any_element()
}

impl Render for Splash {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The animation keeps the keyboard while it plays, whatever opens
        // under it meanwhile: a key pressed to end it must not be typed
        // into a document that cannot be seen.
        if !self.focus_handle.is_focused(window) {
            self.focus_handle.focus(window, cx);
        }
        let length = self.length;
        if self.timer.is_none() {
            self.timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(length).await;
                _ = this.update(cx, |_, cx| cx.emit(SplashFinished));
            }));
        }
        let theme = cx.theme();
        let (page, foreground, muted, gold) = (
            theme.background,
            theme.foreground,
            theme.muted_foreground,
            theme.yellow,
        );
        let backdrop = sky::backdrop(cx);
        let picture = self.picture.clone();
        // The video is brought up to now every time the animation draws.
        let playing = self.video.as_mut().map(|video| {
            video.advance(window.is_window_active(), window);
            video.picture()
        });
        let seconds = length.as_secs_f32();
        let frame = move |moment: f32| {
            let at = moment * seconds;
            // Everything clears together at the end.
            let showing = 1. - progress(at, (seconds - CLEARING, seconds));
            let hint = progress(at, HINT);
            let (scene, hint) = match &picture {
                Some(picture) => (
                    picture_frame(at, seconds, picture, playing.as_ref(), page),
                    // Over a picture of any colors the words need a ground
                    // of their own.
                    div()
                        .px_2()
                        .py_1()
                        .rounded_full()
                        .bg(page.opacity(0.6 * hint))
                        .text_color(foreground.opacity(0.85 * hint)),
                ),
                None => (
                    sky_frame(at, backdrop, foreground, gold),
                    div().text_color(muted.opacity(0.8 * hint)),
                ),
            };
            layer().opacity(showing).child(scene).child(
                layer()
                    .flex()
                    .items_end()
                    .justify_end()
                    .p_4()
                    .child(hint.text_xs().child("按任意键或点击跳过")),
            )
        };

        div()
            .id("startup-animation")
            .test_support()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .track_focus(&self.focus_handle)
            // The window under it is not what a press on it is for.
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(SplashFinished);
                }),
            )
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                // The command key is for the menus, which stay in reach.
                if !event.keystroke.modifiers.platform {
                    cx.stop_propagation();
                    cx.emit(SplashFinished);
                }
            }))
            .child(layer().with_animation(
                "startup-animation",
                Animation::new(length),
                move |_, moment| frame(moment),
            ))
    }
}

/// The stars of the sky at a moment of coming out. An element of its own,
/// since they are drawn from inside the animation, where the theme that
/// colors them is out of reach.
#[derive(IntoElement)]
struct Stars(f32);

impl RenderOnce for Stars {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        sky::star_field(None, self.0, cx)
    }
}

impl Workspace {
    /// Plays the startup animation over the window. With the system's
    /// "reduce motion" on, it does not play.
    pub fn play_startup_animation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cx.reduce_motion() || self.splash.is_some() {
            return;
        }
        let length = Duration::from_secs_f32(self.startup_seconds(cx));
        // A picture that has gone missing leaves the sky to play.
        let picture = self
            .startup_image
            .clone()
            .filter(|sharp| sharp.is_file())
            .map(|sharp| {
                let soft = backdrop::soft_path(&sharp);
                Picture {
                    soft: soft.is_file().then(|| Arc::from(soft)),
                    sharp,
                }
            });
        let splash = cx.new(|cx| Splash::new(length, picture, cx));
        self._splash = Some(cx.subscribe_in(
            &splash,
            window,
            |this, _, _: &SplashFinished, window, cx| this.end_startup_animation(window, cx),
        ));
        self.splash = Some(splash);
        cx.notify();
    }

    /// Plays it now, to see what was set: from the settings panel, which is
    /// put away for it.
    pub fn preview_startup_animation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cx.reduce_motion() {
            window.push_notification(
                Notification::info("系统开了“减弱动态效果”，启动动画不会播放。"),
                cx,
            );
            return;
        }
        // The animation takes the keyboard from the settings, and gives it
        // to the document when it ends.
        self.settings_open = false;
        self.play_startup_animation(window, cx);
    }

    /// Whether the startup animation is over the window.
    pub fn startup_animation_is_playing(&self) -> bool {
        self.splash.is_some()
    }

    fn end_startup_animation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(splash) = self.splash.take() else {
            return;
        };
        self._splash = None;
        splash.update(cx, |splash, _| splash.release(window));
        // The keyboard goes back to the document, which may be another by
        // now than the one the window started with.
        if splash.read(cx).is_focused(window) {
            self.focus_active_pane(window, cx);
        }
        cx.notify();
    }

    pub(super) fn render_splash(&self) -> Option<Entity<Splash>> {
        self.splash.clone()
    }

    /// Whether the startup animation plays when the app starts.
    pub fn startup_animation(&self) -> bool {
        self.startup_animation
    }

    /// Sets that and remembers it.
    pub fn set_startup_animation(&mut self, plays: bool, cx: &mut Context<Self>) {
        self.startup_animation = plays;
        Settings {
            startup_animation: plays,
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// How long the startup animation plays, in seconds.
    pub fn startup_seconds(&self, cx: &App) -> f32 {
        self.startup_seconds.read(cx).value().start()
    }

    /// Sets how long it plays and remembers it.
    pub fn set_startup_seconds(
        &mut self,
        seconds: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let seconds = seconds.clamp(*STARTUP_SECONDS.start(), *STARTUP_SECONDS.end());
        self.startup_seconds
            .update(cx, |slider, cx| slider.set_value(seconds, window, cx));
        self.remember_startup_seconds(seconds, cx);
    }

    pub(super) fn on_startup_seconds_changed(
        &mut self,
        _: Entity<SliderState>,
        event: &SliderEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            // The number beside the slider follows it as it moves.
            SliderEvent::Change(_) => cx.notify(),
            // The file is written once, when the slider is let go.
            SliderEvent::Release(value) => self.remember_startup_seconds(value.start(), cx),
        }
    }

    fn remember_startup_seconds(&mut self, seconds: f32, cx: &mut Context<Self>) {
        Settings {
            startup_animation_seconds: seconds,
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// The picture that plays instead of the sky, if the user chose one:
    /// the copy the app keeps of it.
    pub fn startup_image(&self) -> Option<&Path> {
        self.startup_image.as_deref()
    }

    /// Plays the picture at `source` when the app starts, instead of the
    /// sky. The app keeps a copy of it, made off the main thread.
    pub fn use_startup_image(
        &mut self,
        source: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The settings are found on this thread; see `settings::use_file`.
        let Some(directory) = Settings::directory() else {
            return;
        };
        let store = cx.background_spawn(async move { backdrop::store(&source, &directory) });
        cx.spawn_in(window, async move |this, cx| {
            let stored = store.await;
            _ = this.update_in(cx, |this, window, cx| match stored {
                Ok(image) => this.set_startup_image(Some(image), cx),
                Err(error) => report_error(&error, window, cx),
            });
        })
        .detach();
    }

    /// Remembers the picture, or with `None` goes back to the sky, and
    /// deletes the copy that is replaced.
    pub fn set_startup_image(&mut self, image: Option<PathBuf>, cx: &mut Context<Self>) {
        Settings {
            startup_animation_image: image.clone(),
            ..Settings::load()
        }
        .save();
        let previous = std::mem::replace(&mut self.startup_image, image.map(Arc::from));
        if let Some(previous) =
            previous.filter(|previous| Some(previous) != self.startup_image.as_ref())
        {
            cx.background_spawn(async move { backdrop::remove(&previous) })
                .detach();
        }
        cx.notify();
    }

    pub(super) fn choose_startup_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("用作启动动画".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(source) = paths.await??.and_then(|paths| paths.into_iter().next()) {
                this.update_in(cx, |this, window, cx| {
                    this.use_startup_image(source, window, cx);
                })?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }
}
