//! Moving pictures from a video file, for the wallpaper and the startup
//! animation.
//!
//! The same code plays them on every system: the file is read with a small
//! reader of the MP4 container, its pictures are decoded in software by
//! OpenH264, which is built into the app, and they are drawn as GPUI draws
//! any image. No decoder of the system's is used, since each system has
//! another, and one path that can be tried is worth more than three that
//! cannot.
//!
//! What that costs is the kinds of video: H.264 in an MP4 or QuickTime file,
//! which is what a phone, a screen recording and the sites that give video
//! away nearly always are. Sound is not played.
//!
//! A video is decoded as it plays. At no time is more of it in memory than
//! the file itself and a handful of pictures.

use std::{
    collections::BTreeMap,
    ops::Range,
    path::Path,
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail};
use gpui_kit::{RenderImage, Window};
use openh264::{
    OpenH264API,
    decoder::{Decoder as H264, DecoderConfig, Flush},
};
use openh264_sys2::{DECODER_OPTION_NUM_OF_FRAMES_REMAINING_IN_BUFFER, SBufferInfo};
use re_mp4::{Mp4, StsdBoxContent, TrackKind};

/// The kinds of file a video can be chosen from.
pub const EXTENSIONS: [&str; 3] = ["mp4", "mov", "m4v"];

/// The largest file that is read. A video is held in memory whole while it
/// plays; what belongs behind a page or before a window is a few seconds
/// long and a few megabytes large.
const MAX_FILE_SIZE: u64 = 200 * 1024 * 1024;

/// How many pictures may wait to be handed out in their turn. Pictures
/// leave the decoder a few places out of the order they are shown in; one
/// that never comes must not keep all that follow waiting.
const MAX_WAITING: usize = 16;

/// How many samples in a row may fail to decode before the video is given
/// up as one that cannot be played.
const MAX_FAILURES: usize = 30;

/// How many pictures are decoded ahead of the one showing.
const AHEAD: usize = 2;

/// The longest a single step of the clock is taken for. After the window
/// was out of sight a while, the video goes on from where it was rather
/// than leaping to where it would have been.
const LONGEST_STEP: Duration = Duration::from_millis(100);

/// How far the clock may run ahead of the pictures when they are decoded
/// more slowly than they are shown.
const LONGEST_LEAD: Duration = Duration::from_millis(250);

/// Whether `path` is named as a video is.
pub fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// One picture of a video.
pub struct Frame {
    /// When it is shown, from the start of the video.
    pub at: Duration,
    pub width: u32,
    pub height: u32,
    /// Its pixels, four bytes each: blue, green, red and an opaque alpha,
    /// which is the order GPUI draws from.
    pub pixels: Vec<u8>,
}

/// How the pictures of a video are laid out to be shown as they were meant.
/// A phone held upright writes its pictures lying on their side, and notes
/// in the file that they are to be turned; a camera facing its user may note
/// that they are to be mirrored.
///
/// These are the signs of the first two rows of the matrix a track carries:
/// a pixel at `x`, `y` goes to `a·x + c·y`, `b·x + d·y`, moved back into the
/// picture where that is negative. Only turns by quarters and mirror images
/// are told apart, which is all a camera writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Turn {
    a: i8,
    b: i8,
    c: i8,
    d: i8,
}

impl Turn {
    /// As stored.
    const NONE: Turn = Turn {
        a: 1,
        b: 0,
        c: 0,
        d: 1,
    };

    /// What a track asks for with its matrix. Anything that is neither a
    /// turn by quarters nor a mirror image, a slant say, is shown as stored.
    fn of(a: i32, b: i32, c: i32, d: i32) -> Self {
        let turn = Turn {
            a: a.signum() as i8,
            b: b.signum() as i8,
            c: c.signum() as i8,
            d: d.signum() as i8,
        };
        let upright = turn.a != 0 && turn.d != 0 && turn.b == 0 && turn.c == 0;
        if upright || turn.is_sideways() {
            turn
        } else {
            Turn::NONE
        }
    }

    /// Whether what was wide becomes high.
    fn is_sideways(self) -> bool {
        self.a == 0 && self.d == 0 && self.b != 0 && self.c != 0
    }

    /// The pixels of a picture `width` by `height`, laid out as asked, and
    /// how wide and high it is then.
    fn apply(self, pixels: Vec<u8>, width: usize, height: usize) -> (Vec<u8>, usize, usize) {
        if self == Turn::NONE {
            return (pixels, width, height);
        }
        let sideways = self.is_sideways();
        let (turned_width, turned_height) = if sideways {
            (height, width)
        } else {
            (width, height)
        };
        // Counted from the far edge where the matrix counts backwards.
        let along = |at: usize, length: usize, sign: i8| {
            if sign < 0 { length - 1 - at } else { at }
        };
        let mut turned = vec![0u8; pixels.len()];
        for y in 0..height {
            for x in 0..width {
                // Where the pixel at `x`, `y` ends up.
                let (to_x, to_y) = if sideways {
                    (along(y, height, self.c), along(x, width, self.b))
                } else {
                    (along(x, width, self.a), along(y, height, self.d))
                };
                let from = (y * width + x) * 4;
                let to = (to_y * turned_width + to_x) * 4;
                turned[to..to + 4].copy_from_slice(&pixels[from..from + 4]);
            }
        }
        (turned, turned_width, turned_height)
    }
}

/// One coded picture in the file.
struct Sample {
    /// Where it is in the file.
    bytes: Range<usize>,
    /// Its place among all of them in the order they are shown, which is
    /// not the order they are stored and decoded in.
    place: usize,
    at: Duration,
}

/// Reads a video file picture by picture, in the order they are shown.
pub struct Decoder {
    file: Vec<u8>,
    /// In the order they are stored, which is the order they are decoded in.
    samples: Vec<Sample>,
    /// What the decoder is told about the pictures before the first.
    parameters: Vec<u8>,
    /// How many bytes say how long each unit of a sample is.
    length_size: usize,
    length: Duration,
    turn: Turn,
    h264: H264,
    /// How many samples the decoder has been given.
    fed: usize,
    /// Whether it was asked for the pictures it was still holding.
    drained: bool,
    failures: usize,
    /// The place of the picture handed out next.
    next: usize,
    /// Pictures decoded and waiting for their turn, by their place.
    waiting: BTreeMap<usize, Frame>,
}

fn new_h264() -> Result<H264> {
    // Pictures are left to come out when the decoder has them; made to give
    // one up after every sample, it loses its place among those it still
    // needs for the ones that follow.
    let config = DecoderConfig::new().flush_after_decode(Flush::NoFlush);
    H264::with_api_config(OpenH264API::from_source(), config).context("无法启动视频解码")
}

impl Decoder {
    pub fn open(path: &Path) -> Result<Self> {
        let size = std::fs::metadata(path)
            .with_context(|| format!("无法读取 {}", path.display()))?
            .len();
        if size > MAX_FILE_SIZE {
            bail!(
                "这个视频有 {} MB，太大了（最多 {} MB）。壁纸和启动动画用几秒钟的短片就够。",
                size / (1024 * 1024),
                MAX_FILE_SIZE / (1024 * 1024)
            );
        }
        let (mp4, file) = Mp4::read_file(path)
            .map_err(|error| anyhow::anyhow!("{} 不是能读的视频文件：{error}", path.display()))?;
        let track = mp4
            .tracks()
            .values()
            .find(|track| track.kind == Some(TrackKind::Video))
            .with_context(|| format!("{} 里没有画面", path.display()))?;
        let avc = match &track.trak(&mp4).mdia.minf.stbl.stsd.contents {
            StsdBoxContent::Avc1(avc) => &avc.avcc,
            other => {
                let codec = match other {
                    StsdBoxContent::Hev1(_) | StsdBoxContent::Hvc1(_) => "HEVC（H.265）".into(),
                    StsdBoxContent::Av01(_) => "AV1".into(),
                    StsdBoxContent::Vp08(_) => "VP8".into(),
                    StsdBoxContent::Vp09(_) => "VP9".into(),
                    _ => track.codec_string(&mp4).unwrap_or_else(|| "别的".into()),
                };
                bail!("只能播放 H.264 编码的视频，这个文件是 {codec} 编码的。请先转成 H.264。");
            }
        };

        let matrix = &track.trak(&mp4).tkhd.matrix;
        let turn = Turn::of(matrix.a, matrix.b, matrix.c, matrix.d);

        let mut parameters = Vec::new();
        for set in avc
            .sequence_parameter_sets
            .iter()
            .chain(&avc.picture_parameter_sets)
        {
            parameters.extend_from_slice(&[0, 0, 0, 1]);
            parameters.extend_from_slice(&set.bytes);
        }

        let timescale = track.timescale.max(1) as f64;
        let seconds = |units: i64| Duration::from_secs_f64(units.max(0) as f64 / timescale);
        let mut samples = Vec::with_capacity(track.samples.len());
        let mut length = Duration::ZERO;
        for sample in &track.samples {
            let bytes = sample.byte_range();
            if bytes.end > file.len() {
                // The file was cut short: what is whole of it plays.
                break;
            }
            let at = seconds(sample.composition_timestamp);
            length = length.max(seconds(
                sample.composition_timestamp + sample.duration as i64,
            ));
            samples.push(Sample {
                bytes,
                place: 0,
                at,
            });
        }
        if samples.is_empty() {
            bail!("{} 里没有画面", path.display());
        }
        let mut shown: Vec<usize> = (0..samples.len()).collect();
        shown.sort_by_key(|&index| samples[index].at);
        for (place, index) in shown.into_iter().enumerate() {
            samples[index].place = place;
        }

        Ok(Self {
            file,
            samples,
            parameters,
            length_size: usize::from(avc.length_size_minus_one) + 1,
            length,
            turn,
            h264: new_h264()?,
            fed: 0,
            drained: false,
            failures: 0,
            next: 0,
            waiting: BTreeMap::new(),
        })
    }

    /// How long the video plays.
    pub fn length(&self) -> Duration {
        self.length
    }

    /// The next picture in the order they are shown, or `None` after the
    /// last.
    pub fn next_frame(&mut self) -> Result<Option<Frame>> {
        loop {
            if let Some(frame) = self.waiting.remove(&self.next) {
                self.next += 1;
                return Ok(Some(frame));
            }
            let stuck = self.waiting.len() > MAX_WAITING;
            if !stuck && self.fed < self.samples.len() {
                self.feed()?;
            } else if !stuck && !self.drained {
                self.drain();
            } else {
                // The picture whose turn it is did not come, or there are
                // no more: the earliest of those that did is next.
                return Ok(self.waiting.pop_first().map(|(place, frame)| {
                    self.next = place + 1;
                    frame
                }));
            }
        }
    }

    /// Starts over from the first picture.
    pub fn rewind(&mut self) -> Result<()> {
        self.h264 = new_h264()?;
        self.fed = 0;
        self.drained = false;
        self.failures = 0;
        self.next = 0;
        self.waiting.clear();
        Ok(())
    }

    /// Gives the decoder the next sample, and keeps the picture it hands
    /// back, if it does: one of an earlier sample as a rule.
    fn feed(&mut self) -> Result<()> {
        let index = self.fed;
        self.fed += 1;
        // The file says how long each unit is; the decoder wants each to
        // begin with a mark instead.
        let mut units = if index == 0 {
            self.parameters.clone()
        } else {
            Vec::new()
        };
        let sample = &self.file[self.samples[index].bytes.clone()];
        let mut at = 0;
        while at + self.length_size <= sample.len() {
            let length = sample[at..at + self.length_size]
                .iter()
                .fold(0usize, |length, byte| (length << 8) | usize::from(*byte));
            at += self.length_size;
            let Some(unit) = sample.get(at..at + length) else {
                break;
            };
            units.extend_from_slice(&[0, 0, 0, 1]);
            units.extend_from_slice(unit);
            at += length;
        }

        let mut planes = [null_mut::<u8>(); 3];
        // Samples are told apart by their number, which comes back with the
        // picture: the decoder gives pictures out in an order of its own.
        let mut info = SBufferInfo {
            uiInBsTimeStamp: index as u64,
            ..SBufferInfo::default()
        };
        // SAFETY: the decoder reads `units` during the call only, and
        // writes three pointers and the description of a picture.
        let state = unsafe {
            self.h264.raw_api().decode_frame_no_delay(
                units.as_ptr(),
                units.len() as i32,
                planes.as_mut_ptr(),
                &raw mut info,
            )
        };
        if state != 0 {
            self.failures += 1;
            if self.failures > MAX_FAILURES {
                bail!("这个视频解不出来，它用了解码器不支持的编码方式");
            }
        } else {
            self.failures = 0;
        }
        self.keep(&planes, &info);
        Ok(())
    }

    /// Asks the decoder for the pictures it still holds, once it has been
    /// given every sample.
    fn drain(&mut self) {
        self.drained = true;
        for _ in 0..=MAX_WAITING {
            let mut left: i32 = 0;
            let mut planes = [null_mut::<u8>(); 3];
            let mut info = SBufferInfo::default();
            // SAFETY: the option is a number, read into one; the rest is as
            // in `feed`.
            unsafe {
                let decoder = self.h264.raw_api();
                decoder.get_option(
                    DECODER_OPTION_NUM_OF_FRAMES_REMAINING_IN_BUFFER,
                    (&raw mut left).cast(),
                );
                if left <= 0 {
                    return;
                }
                decoder.flush_frame(planes.as_mut_ptr(), &raw mut info);
            }
            if !self.keep(&planes, &info) {
                return;
            }
        }
    }

    /// Takes a picture the decoder handed over, if it did. Its memory is the
    /// decoder's and good until the next call, so the picture is copied out
    /// at once, in the form it is drawn in.
    fn keep(&mut self, planes: &[*mut u8; 3], info: &SBufferInfo) -> bool {
        if info.iBufferStatus != 1 || planes.iter().any(|plane| plane.is_null()) {
            return false;
        }
        let Some(sample) = self.samples.get(info.uiOutYuvTimeStamp as usize) else {
            return false;
        };
        // SAFETY: with a picture ready, this is the member the decoder
        // filled in.
        let buffer = unsafe { info.UsrData.sSystemBuffer };
        let (width, height) = (buffer.iWidth as usize, buffer.iHeight as usize);
        let (luma_stride, chroma_stride) = (buffer.iStride[0] as usize, buffer.iStride[1] as usize);
        if width == 0 || height == 0 || luma_stride < width || chroma_stride < width.div_ceil(2) {
            return false;
        }
        // SAFETY: the three planes are as large as the description says:
        // one row of the stride's length for every row of the picture, and
        // for every second row in the two planes of color.
        let (luma, blue, red) = unsafe {
            let chroma_rows = height.div_ceil(2);
            (
                std::slice::from_raw_parts(planes[0], luma_stride * height),
                std::slice::from_raw_parts(planes[1], chroma_stride * chroma_rows),
                std::slice::from_raw_parts(planes[2], chroma_stride * chroma_rows),
            )
        };
        let pixels = to_bgra(luma, blue, red, width, height, luma_stride, chroma_stride);
        // The still made of a video and the pictures it plays are the same
        // pictures, turned here once for both.
        let (pixels, width, height) = self.turn.apply(pixels, width, height);
        self.waiting.insert(
            sample.place,
            Frame {
                at: sample.at,
                width: width as u32,
                height: height as u32,
                pixels,
            },
        );
        true
    }
}

/// Turns a picture as video stores it, brightness and two colors at half
/// the size, into blue, green, red and alpha for every pixel.
fn to_bgra(
    luma: &[u8],
    blue: &[u8],
    red: &[u8],
    width: usize,
    height: usize,
    luma_stride: usize,
    chroma_stride: usize,
) -> Vec<u8> {
    // Video keeps brightness between 16 and 235. How the colors are weighed
    // depends on the standard, which goes by size where the file does not
    // say: the one of high definition from 720 lines up, the older below.
    // The weights are in 1/1024ths.
    let (red_from_red, green_from_blue, green_from_red, blue_from_blue) = if height >= 720 {
        (1836, 218, 546, 2163)
    } else {
        (1634, 401, 832, 2066)
    };
    let mut pixels = vec![0u8; width * height * 4];
    for (row, line) in pixels.chunks_exact_mut(width * 4).enumerate() {
        let luma = &luma[row * luma_stride..][..width];
        let blue = &blue[row / 2 * chroma_stride..];
        let red = &red[row / 2 * chroma_stride..];
        for (column, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let bright = (i32::from(luma[column]) - 16) * 1192;
            let b = i32::from(blue[column / 2]) - 128;
            let r = i32::from(red[column / 2]) - 128;
            let level = |value: i32| (value >> 10).clamp(0, 255) as u8;
            pixel[0] = level(bright + blue_from_blue * b);
            pixel[1] = level(bright - green_from_blue * b - green_from_red * r);
            pixel[2] = level(bright + red_from_red * r);
            pixel[3] = 255;
        }
    }
    pixels
}

/// The first picture of the video at `path`, as a still.
pub fn first_frame(path: &Path) -> Result<image::RgbaImage> {
    let mut decoder = Decoder::open(path)?;
    let frame = decoder
        .next_frame()?
        .with_context(|| format!("{} 里没有能解出来的画面", path.display()))?;
    let mut pixels = frame.pixels;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    image::RgbaImage::from_raw(frame.width, frame.height, pixels).context("视频的画面大小不对")
}

/// Where pictures come from to be played: a decoder, or in a test something
/// that stands for one.
trait Pictures {
    fn next_frame(&mut self) -> Result<Option<Frame>>;
    fn rewind(&mut self) -> Result<()>;
    fn length(&self) -> Duration;
}

impl Pictures for Decoder {
    fn next_frame(&mut self) -> Result<Option<Frame>> {
        Decoder::next_frame(self)
    }

    fn rewind(&mut self) -> Result<()> {
        Decoder::rewind(self)
    }

    fn length(&self) -> Duration {
        Decoder::length(self)
    }
}

/// Hands the pictures of a video to `hand_over` one after another, and with
/// `repeat` starts over after the last, each time round later by the
/// video's whole length. It ends when `hand_over` says nobody takes them
/// any more, when `stopped` is set, or when the video cannot go on.
///
/// A video that gives no picture in a whole round is one that cannot go
/// on: started over again and again it would never hand anything over, and
/// so never learn that nobody is waiting.
fn play(
    pictures: &mut impl Pictures,
    repeat: bool,
    stopped: &AtomicBool,
    mut hand_over: impl FnMut(Result<Frame>) -> bool,
) {
    let mut played = Duration::ZERO;
    let mut this_round = 0usize;
    while !stopped.load(Ordering::Relaxed) {
        let next = match pictures.next_frame() {
            Ok(Some(mut frame)) => {
                this_round += 1;
                frame.at += played;
                Ok(frame)
            }
            Ok(None) if repeat && this_round > 0 && !pictures.length().is_zero() => {
                played += pictures.length();
                this_round = 0;
                match pictures.rewind() {
                    Ok(()) => continue,
                    Err(error) => Err(error),
                }
            }
            Ok(None) if this_round == 0 => Err(anyhow::anyhow!("这个视频里没有能解出来的画面")),
            Ok(None) => return,
            Err(error) => Err(error),
        };
        let failed = next.is_err();
        if !hand_over(next) || failed {
            return;
        }
    }
}

/// Plays a video: decodes it off the main thread, a little ahead of where
/// it is, and holds the picture that is due.
///
/// Whoever draws it calls [`Player::advance`] each time the window is drawn
/// and draws [`Player::picture`].
pub struct Player {
    /// Pictures from the thread that decodes, in the order they are shown.
    /// When the player goes, the thread finds nobody to hand them to and
    /// ends.
    frames: mpsc::Receiver<Result<Frame>>,
    /// The picture on screen, and when in the video it belongs.
    showing: Option<(Arc<RenderImage>, Duration)>,
    /// The picture after it, until it is due.
    coming: Option<Frame>,
    /// Where in the video the playing has come.
    clock: Duration,
    last_step: Option<Instant>,
    ended: bool,
    failure: Option<String>,
    /// Tells the thread that decodes to stop, when the player is gone.
    stopped: Arc<AtomicBool>,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

impl Player {
    /// Starts decoding the video at `path`. With `repeat` it starts over
    /// when it ends; without, its last picture stays.
    pub fn open(path: Arc<Path>, repeat: bool) -> Self {
        let (decoded, frames) = mpsc::sync_channel(AHEAD);
        let mut player = Self::from_frames(frames);
        let stopped = player.stopped.clone();
        // A thread of its own: it waits, for as long as the video is not
        // being watched, for room to put the next picture.
        let spawned = std::thread::Builder::new()
            .name("video".into())
            .spawn(move || {
                let mut decoder = match Decoder::open(&path) {
                    Ok(decoder) => decoder,
                    Err(error) => {
                        _ = decoded.send(Err(error));
                        return;
                    }
                };
                play(&mut decoder, repeat, &stopped, |frame| {
                    decoded.send(frame).is_ok()
                });
            });
        if let Err(error) = spawned {
            player.failure = Some(format!("无法播放视频：{error}"));
        }
        player
    }

    /// A player of the pictures that arrive on `frames`.
    pub fn from_frames(frames: mpsc::Receiver<Result<Frame>>) -> Self {
        Self {
            frames,
            showing: None,
            coming: None,
            clock: Duration::ZERO,
            last_step: None,
            ended: false,
            failure: None,
            stopped: Arc::default(),
        }
    }

    /// The picture to draw now, once the first has been decoded.
    pub fn picture(&self) -> Option<Arc<RenderImage>> {
        self.showing.as_ref().map(|(picture, _)| picture.clone())
    }

    /// When in the video the picture showing belongs.
    pub fn showing_at(&self) -> Option<Duration> {
        self.showing.as_ref().map(|(_, at)| *at)
    }

    /// Whether more pictures are to come.
    pub fn is_playing(&self) -> bool {
        !self.ended && self.failure.is_none()
    }

    /// Why it stopped, if it stopped for not being able to go on.
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// Brings the picture up to now. While `moving` is not set, the time
    /// that passes is not counted, and the picture stays as it is: the
    /// window is behind another, or the user asked for less motion. The
    /// first picture shows either way.
    pub fn advance(&mut self, moving: bool, window: &mut Window) {
        let now = Instant::now();
        let step = match (moving, self.last_step) {
            (true, Some(last)) => (now - last).min(LONGEST_STEP),
            _ => Duration::ZERO,
        };
        self.last_step = moving.then_some(now);
        self.advance_by(step, window);
    }

    /// Brings the picture up to `step` later than it was.
    pub fn advance_by(&mut self, step: Duration, window: &mut Window) {
        self.clock += step;
        // Of several pictures that have come due, only the last is shown.
        let mut due = None;
        loop {
            if self.coming.is_none() {
                match self.frames.try_recv() {
                    Ok(Ok(frame)) => self.coming = Some(frame),
                    Ok(Err(error)) => {
                        self.failure = Some(format!("{error:#}"));
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        // The pictures are not keeping up: the clock waits
                        // for them rather than running away.
                        let latest = self.showing.as_ref().map_or(Duration::ZERO, |(_, at)| *at);
                        self.clock = self.clock.min(latest + LONGEST_LEAD);
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.ended = true;
                        break;
                    }
                }
            }
            let nothing_shown = self.showing.is_none() && due.is_none();
            match &self.coming {
                Some(frame) if frame.at <= self.clock || nothing_shown => due = self.coming.take(),
                _ => break,
            }
        }
        let Some(frame) = due else {
            return;
        };
        let Some(buffer) = image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels)
        else {
            return;
        };
        let picture = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
        if let Some((replaced, _)) = self.showing.replace((picture, frame.at)) {
            // GPUI keeps every image it has drawn until told otherwise.
            _ = window.drop_image(replaced);
        }
    }

    /// Lets go of the picture showing, when the video is no longer drawn.
    pub fn release(&mut self, window: &mut Window) {
        if let Some((picture, _)) = self.showing.take() {
            _ = window.drop_image(picture);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/video")
            .join(name)
    }

    /// Which of red, green and blue a picture mostly is, by its middle.
    fn color(frame: &Frame) -> char {
        let middle = ((frame.height / 2 * frame.width + frame.width / 2) * 4) as usize;
        let (b, g, r) = (
            frame.pixels[middle],
            frame.pixels[middle + 1],
            frame.pixels[middle + 2],
        );
        assert_eq!(frame.pixels[middle + 3], 255);
        match (r > 150, g > 150, b > 150) {
            (true, false, false) => 'r',
            (false, true, false) => 'g',
            (false, false, true) => 'b',
            _ => panic!("a picture of no plain color: r {r} g {g} b {b}"),
        }
    }

    fn all_frames(decoder: &mut Decoder) -> Vec<Frame> {
        std::iter::from_fn(|| decoder.next_frame().unwrap()).collect()
    }

    #[test]
    fn pictures_come_in_the_order_they_are_shown_and_in_their_colors() {
        // Two red pictures, two green, two blue, a tenth of a second each.
        // The file stores them in another order, and the decoder hands
        // them out in a third.
        for name in ["colors.mp4", "colors.mov"] {
            let mut decoder = Decoder::open(&fixture(name)).unwrap();
            assert_eq!(decoder.length(), Duration::from_millis(600), "{name}");
            let frames = all_frames(&mut decoder);
            let colors: String = frames.iter().map(color).collect();
            assert_eq!(colors, "rrggbb", "{name}");
            let times: Vec<u128> = frames.iter().map(|frame| frame.at.as_millis()).collect();
            assert_eq!(times, [0, 100, 200, 300, 400, 500], "{name}");
            for frame in &frames {
                assert_eq!((frame.width, frame.height), (64, 48));
                assert_eq!(frame.pixels.len(), 64 * 48 * 4);
            }
            // After the last there is no more, however often it is asked.
            assert!(decoder.next_frame().unwrap().is_none());
            assert!(decoder.next_frame().unwrap().is_none());
        }
    }

    #[test]
    fn a_video_plays_again_from_the_start() {
        let mut decoder = Decoder::open(&fixture("colors.mp4")).unwrap();
        let first: String = all_frames(&mut decoder).iter().map(color).collect();
        decoder.rewind().unwrap();
        let again: String = all_frames(&mut decoder).iter().map(color).collect();
        assert_eq!((first.as_str(), again.as_str()), ("rrggbb", "rrggbb"));

        // Also when it is started over in the middle.
        decoder.rewind().unwrap();
        decoder.next_frame().unwrap();
        decoder.next_frame().unwrap();
        decoder.next_frame().unwrap();
        decoder.rewind().unwrap();
        let from_the_middle: String = all_frames(&mut decoder).iter().map(color).collect();
        assert_eq!(from_the_middle, "rrggbb");
    }

    #[test]
    fn the_first_picture_is_had_as_a_still() {
        let still = first_frame(&fixture("colors.mp4")).unwrap();
        assert_eq!(still.dimensions(), (64, 48));
        let pixel = still.get_pixel(32, 24).0;
        assert!(
            pixel[0] > 150 && pixel[1] < 80 && pixel[2] < 80,
            "{pixel:?}"
        );
        assert_eq!(pixel[3], 255);
    }

    #[test]
    fn what_cannot_be_played_is_refused_in_words() {
        let why = |path: &Path| format!("{:#}", Decoder::open(path).err().expect("refused"));
        // Another way of coding video than the one that is built in.
        let hevc = why(&fixture("hevc.mp4"));
        assert!(hevc.contains("H.264") && hevc.contains("HEVC"), "{hevc}");

        let scratch = std::env::temp_dir().join(format!("fasttext-video-{}", std::process::id()));
        std::fs::create_dir_all(&scratch).unwrap();
        // No video at all.
        let text = scratch.join("text.mp4");
        std::fs::write(&text, "not a video").unwrap();
        assert!(why(&text).contains("不是能读的视频文件"));
        assert!(why(&scratch.join("missing.mp4")).contains("无法读取"));

        // One cut off in the middle plays as far as it is whole, or is
        // refused; it does not bring the app down.
        let whole = std::fs::read(fixture("colors.mp4")).unwrap();
        for keep in [whole.len() / 2, whole.len() - 40] {
            let cut = scratch.join("cut.mp4");
            std::fs::write(&cut, &whole[..keep]).unwrap();
            if let Ok(mut decoder) = Decoder::open(&cut) {
                while let Ok(Some(_)) = decoder.next_frame() {}
            }
        }
        std::fs::remove_dir_all(scratch).unwrap();
    }

    #[test]
    fn a_video_written_on_its_side_is_shown_upright() {
        // 64 by 48 as stored, red on the left and blue on the right, with
        // the note a phone held upright leaves: turn a quarter to the right.
        // The system's own player shows it 48 by 64, red above blue.
        let mut decoder = Decoder::open(&fixture("sideways.mov")).unwrap();
        let frame = decoder.next_frame().unwrap().unwrap();
        assert_eq!((frame.width, frame.height), (48, 64));
        let color_at = |x: u32, y: u32| {
            let at = ((y * frame.width + x) * 4) as usize;
            (frame.pixels[at + 2] > 150, frame.pixels[at] > 150)
        };
        for x in [4, 24, 44] {
            assert_eq!(color_at(x, 8), (true, false), "red at the top, at {x}");
            assert_eq!(color_at(x, 56), (false, true), "blue at the bottom, at {x}");
        }
        // The still made of it is the same picture.
        assert_eq!(
            first_frame(&fixture("sideways.mov")).unwrap().dimensions(),
            (48, 64)
        );
    }

    #[test]
    fn pictures_are_turned_by_quarters_and_mirrored() {
        // What a file says, in sixteenths of sixteen bits.
        let one = 0x1_0000;
        let upright = Turn::of(one, 0, 0, one);
        let to_the_right = Turn::of(0, one, -one, 0);
        let upside_down = Turn::of(-one, 0, 0, -one);
        let to_the_left = Turn::of(0, -one, one, 0);
        let mirrored = Turn::of(-one, 0, 0, one);
        assert_eq!(upright, Turn::NONE);
        // A slant is neither a turn nor a mirror image, and left alone.
        assert_eq!(Turn::of(one, one, 0, one), Turn::NONE);

        // Two rows of three pixels, each marked with its number:
        //   1 2 3
        //   4 5 6
        let pixels: Vec<u8> = (1..=6).flat_map(|mark| [mark; 4]).collect();
        let laid = |turn: Turn| {
            let (pixels, width, height) = turn.apply(pixels.clone(), 3, 2);
            let marks: Vec<u8> = pixels.chunks(4).map(|pixel| pixel[0]).collect();
            (marks, width, height)
        };
        assert_eq!(laid(upright), (vec![1, 2, 3, 4, 5, 6], 3, 2));
        // To the right, what was the left edge is the top.
        assert_eq!(laid(to_the_right), (vec![4, 1, 5, 2, 6, 3], 2, 3));
        assert_eq!(laid(to_the_left), (vec![3, 6, 2, 5, 1, 4], 2, 3));
        assert_eq!(laid(upside_down), (vec![6, 5, 4, 3, 2, 1], 3, 2));
        assert_eq!(laid(mirrored), (vec![3, 2, 1, 6, 5, 4], 3, 2));
    }

    /// Stands for a video of so many pictures, a second long, and counts
    /// how often it was started over.
    struct Stub {
        pictures: usize,
        given: usize,
        rewound: usize,
    }

    impl Pictures for Stub {
        fn next_frame(&mut self) -> Result<Option<Frame>> {
            if self.given == self.pictures {
                return Ok(None);
            }
            self.given += 1;
            Ok(Some(Frame {
                at: Duration::from_millis(100 * self.given as u64),
                width: 1,
                height: 1,
                pixels: vec![0; 4],
            }))
        }

        fn rewind(&mut self) -> Result<()> {
            self.rewound += 1;
            self.given = 0;
            Ok(())
        }

        fn length(&self) -> Duration {
            Duration::from_secs(1)
        }
    }

    #[test]
    fn a_video_that_gives_no_picture_is_given_up_not_started_over_for_ever() {
        let mut empty = Stub {
            pictures: 0,
            given: 0,
            rewound: 0,
        };
        let mut handed = Vec::new();
        play(&mut empty, true, &AtomicBool::new(false), |frame| {
            handed.push(
                frame
                    .map(|frame| frame.at)
                    .map_err(|error| error.to_string()),
            );
            true
        });
        assert_eq!(empty.rewound, 0);
        assert_eq!(handed, [Err("这个视频里没有能解出来的画面".to_string())]);
    }

    #[test]
    fn playing_ends_when_nobody_takes_the_pictures_or_it_is_told_to_stop() {
        let video = || Stub {
            pictures: 3,
            given: 0,
            rewound: 0,
        };
        // Round after round, each later by the video's length, until the
        // seventh picture is not taken.
        let mut times = Vec::new();
        let mut looping = video();
        play(&mut looping, true, &AtomicBool::new(false), |frame| {
            times.push(frame.unwrap().at.as_millis());
            times.len() < 7
        });
        assert_eq!(times, [100, 200, 300, 1100, 1200, 1300, 2100]);
        assert_eq!(looping.rewound, 2);

        // Told to stop, it stops without handing another over.
        let stopped = AtomicBool::new(false);
        let mut taken = 0;
        play(&mut video(), true, &stopped, |_| {
            taken += 1;
            stopped.store(taken == 5, Ordering::Relaxed);
            true
        });
        assert_eq!(taken, 5);

        // Played once, it ends after its last picture.
        let mut once = video();
        let mut taken = 0;
        play(&mut once, false, &AtomicBool::new(false), |_| {
            taken += 1;
            true
        });
        assert_eq!((taken, once.rewound), (3, 0));
    }

    #[test]
    fn videos_are_known_by_how_their_files_are_named() {
        assert!(is_video(Path::new("/a/clip.mp4")));
        assert!(is_video(Path::new("clip.MOV")));
        assert!(is_video(Path::new("clip.m4v")));
        assert!(!is_video(Path::new("picture.gif")));
        assert!(!is_video(Path::new("mp4")));
    }

    #[test]
    fn brightness_and_color_come_out_as_red_green_and_blue() {
        // One pixel each of black, white and the purest red video has, as
        // the older standard writes them.
        let pixel = |y: u8, cb: u8, cr: u8| {
            let pixels = to_bgra(&[y], &[cb], &[cr], 1, 1, 1, 1);
            (pixels[2], pixels[1], pixels[0], pixels[3])
        };
        assert_eq!(pixel(16, 128, 128), (0, 0, 0, 255));
        assert_eq!(pixel(235, 128, 128), (254, 254, 254, 255));
        let (r, g, b, _) = pixel(81, 90, 240);
        assert!(r > 250 && g < 5 && b < 5, "r {r} g {g} b {b}");
    }
}
