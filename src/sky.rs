//! A starry sky: at night, or in the light theme at dusk, with stars
//! scattered over it. It is the panel behind the block being edited in the
//! live view, when the user chooses it, and what the startup animation
//! plays in front of.
//!
//! In the panel the stars are under the text being written, so they are
//! kept small and faint: a dot the size and strength of a full stop would
//! be read as one.

use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;

/// The side of the squares the sky is divided into. Each holds one star at
/// most, which keeps stars from clumping.
const CELL: f32 = 20.;

/// The share of those squares that hold a star.
const DENSITY: f32 = 0.5;

/// The share of the stars that are bright ones, drawn with rays.
const BRIGHT: f32 = 0.12;

/// How far a bright star's rays reach, in radii of the star.
const RAYS: f32 = 3.;

/// The part of a line's height where full stops and commas sit, from its
/// top (0) to its bottom (1). A dot there, however faint, reads as one.
const STOPS: (f32, f32) = (0.55, 0.85);

/// How close to the edge of the sky a star may come.
const EDGE: f32 = 3.;

/// How long the stars take to come out when a block opens.
const RISE: Duration = Duration::from_millis(2200);

/// The sky's colors from left to right and how strongly they lie over what
/// is under them, at night and at dusk.
const NIGHT: (u32, u32, f32) = (0x2b3a8f, 0x5b2a86, 0.5);
const DUSK: (u32, u32, f32) = (0x8ea2ff, 0xd9a3ff, 0.34);

/// The colors of a whole sky from its top to its bottom, at night and at
/// dusk: what the wash above comes to over the page of either theme.
const NIGHT_WHOLE: (u32, u32) = (0x10143a, 0x2c164a);
const DUSK_WHOLE: (u32, u32) = (0xe4e9ff, 0xf4e4ff);

/// What the stars are colored with: most of them the first, the rest shared
/// between the other two.
const NIGHT_STARS: [u32; 3] = [0xffffff, 0xbcd4ff, 0xffe7a3];
const DUSK_STARS: [u32; 3] = [0x4f46e5, 0x9333ea, 0xf59e0b];

/// Where the lines of the text written over the sky lie: the top of the
/// first one, and how high each is.
#[derive(Debug, Clone, Copy)]
pub struct Lines {
    pub first: f32,
    pub height: f32,
}

/// A star of the sky.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Star {
    /// Where its center is, from the sky's top left corner.
    center: (f32, f32),
    radius: f32,
    /// How strongly it shows once it is out, from 0 to 1.
    glow: f32,
    /// Whether it is one of the bright ones, drawn with rays.
    bright: bool,
    /// Which of the stars' colors it has.
    tint: usize,
    /// When it comes out, from 0 (first) to 1 (last).
    rises: f32,
}

impl Star {
    /// How far from its center the star is drawn.
    fn reach(&self) -> f32 {
        if self.bright {
            self.radius * RAYS
        } else {
            self.radius
        }
    }

    /// How strongly the star shows at a moment of the sky coming out, from
    /// 0 to 1: nothing before its turn, then a flare, then its own glow.
    fn shine(&self, moment: f32) -> f32 {
        let since = ((moment - self.rises * 0.55) / 0.45).clamp(0., 1.);
        let out = since * since * (3. - 2. * since);
        let flare = (since * std::f32::consts::PI).sin() * 0.7;
        (self.glow * out * (1. + flare)).min(1.)
    }
}

/// A number that looks random and is always the same for the same square
/// and `draw`.
fn scatter(column: u32, row: u32, draw: u32) -> f32 {
    let mut mixed = column.wrapping_mul(0x9e37_79b1)
        ^ row.wrapping_mul(0x85eb_ca77)
        ^ draw.wrapping_mul(0xc2b2_ae3d);
    mixed ^= mixed >> 15;
    mixed = mixed.wrapping_mul(0x2c1b_3c6d);
    mixed ^= mixed >> 12;
    mixed = mixed.wrapping_mul(0x297a_2d39);
    mixed ^= mixed >> 15;
    (mixed >> 8) as f32 / (1u32 << 24) as f32
}

/// The stars of a sky `width` by `height`, with `lines` of text over it if
/// there is any.
///
/// Where a star is depends on nothing but the square it is in, so a sky that
/// grows keeps the stars it had: the panel gets taller with every line
/// written, and stars that moved then would be a distraction. A star shows
/// whole or not at all, so none is cut by the panel's edge.
///
/// Under text, the bright ones keep to the gaps between the lines, and to
/// the one above the first: rays across a character would read as a stroke
/// of it. The others go anywhere but where a full stop would sit.
fn stars(width: f32, height: f32, lines: Option<Lines>) -> Vec<Star> {
    let columns = (width / CELL).ceil().max(0.) as u32;
    let rows = (height / CELL).ceil().max(0.) as u32;
    let mut stars = Vec::new();
    for row in 0..rows {
        for column in 0..columns {
            let draw = |draw: u32| scatter(column, row, draw);
            if draw(0) >= DENSITY {
                continue;
            }
            let bright = draw(1) < BRIGHT;
            let mut star = Star {
                center: (
                    (column as f32 + draw(2)) * CELL,
                    (row as f32 + draw(3)) * CELL,
                ),
                radius: if bright {
                    0.9 + 0.3 * draw(4)
                } else {
                    0.45 + 0.4 * draw(4)
                },
                glow: if bright {
                    0.75 + 0.25 * draw(5)
                } else {
                    0.28 + 0.3 * draw(5)
                },
                bright,
                tint: match draw(6) {
                    tint if tint < 0.64 => 0,
                    tint if tint < 0.82 => 1,
                    _ => 2,
                },
                rises: draw(7),
            };
            let room = star.reach() + EDGE;
            if let Some(lines) = lines {
                let line_height = lines.height.max(1.);
                if bright {
                    let gap = ((star.center.1 - lines.first) / line_height).round();
                    // The gap above the first line is as low as a star fits.
                    star.center.1 = (lines.first + gap * line_height).max(room);
                } else {
                    let within =
                        (star.center.1 - lines.first).rem_euclid(line_height) / line_height;
                    if (STOPS.0..STOPS.1).contains(&within) {
                        // Down into the gap under the line's characters.
                        let share = (within - STOPS.0) / (STOPS.1 - STOPS.0);
                        let moved = STOPS.1 + share * (1. - STOPS.1);
                        star.center.1 += (moved - within) * line_height;
                    }
                }
            }
            let (x, y) = star.center;
            if x >= room && y >= room && x <= width - room && y <= height - room {
                stars.push(star);
            }
        }
    }
    stars
}

/// Paints the stars of the sky in `bounds`, as they are at `moment` of
/// coming out.
fn paint_stars(
    bounds: Bounds<Pixels>,
    lines: Option<Lines>,
    moment: f32,
    colors: [u32; 3],
    window: &mut Window,
) {
    for star in stars(bounds.size.width.into(), bounds.size.height.into(), lines) {
        let color = Hsla::from(rgb(colors[star.tint])).opacity(star.shine(moment));
        let center = bounds.origin + point(px(star.center.0), px(star.center.1));
        let around = |width: f32, height: f32| {
            Bounds::centered_at(center, size(px(width * 2.), px(height * 2.)))
        };
        if star.bright {
            // Rays, thinner and fainter than the star they come from.
            let (ray, reach) = (star.radius * 0.38, star.reach());
            let faint = color.opacity(color.a * 0.6);
            window.paint_quad(fill(around(reach, ray), faint).corner_radii(px(ray)));
            window.paint_quad(fill(around(ray, reach), faint).corner_radii(px(ray)));
        }
        window.paint_quad(
            fill(around(star.radius, star.radius), color).corner_radii(px(star.radius)),
        );
    }
}

/// The stars alone, as wide and as high as what they are put in and as
/// they are at `moment` of coming out, from 0 to 1. `lines` are those of
/// the text written over them, if any is.
pub fn star_field(lines: Option<Lines>, moment: f32, cx: &App) -> impl IntoElement + use<> {
    let colors = if cx.theme().is_dark() {
        NIGHT_STARS
    } else {
        DUSK_STARS
    };
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| paint_stars(bounds, lines, moment, colors, window),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The colors of a whole sky, with nothing showing through it: what the
/// startup animation plays in front of.
pub fn backdrop(cx: &App) -> Background {
    let (top, bottom) = if cx.theme().is_dark() {
        NIGHT_WHOLE
    } else {
        DUSK_WHOLE
    };
    linear_gradient(
        160.,
        linear_color_stop(rgb(top), 0.),
        linear_color_stop(rgb(bottom), 1.),
    )
}

/// The starry sky as a wash over a panel, as wide and as high as the panel
/// it is put in, under `lines` of text. The stars come out one after
/// another when it first shows and then stay as they are; `id` tells one
/// showing from the next.
pub fn starry(id: impl Into<ElementId>, lines: Lines, cx: &App) -> AnyElement {
    let (left, right, strength) = if cx.theme().is_dark() { NIGHT } else { DUSK };
    let layer = || div().absolute().top_0().left_0().size_full();
    let sky = layer().rounded(px(8.)).bg(linear_gradient(
        100.,
        linear_color_stop(Hsla::from(rgb(left)).opacity(strength), 0.),
        linear_color_stop(Hsla::from(rgb(right)).opacity(strength), 1.),
    ));
    if cx.reduce_motion() {
        return sky
            .child(star_field(Some(lines), 1., cx))
            .into_any_element();
    }
    // Read out here: the animation runs long after `cx` is gone.
    let colors = if cx.theme().is_dark() {
        NIGHT_STARS
    } else {
        DUSK_STARS
    };
    sky.child(
        layer().with_animation(id, Animation::new(RISE), move |layer, moment| {
            layer.child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        paint_stars(bounds, Some(lines), moment, colors, window)
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
        }),
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    // `super::*` also carries GPUI's `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    use super::*;

    /// A panel one line of body text high, in a page of reading width, and
    /// where that text lies in it.
    const LINE: (f32, f32) = (764., 37.);
    const TEXT: Lines = Lines {
        first: 5.,
        height: 27.,
    };

    #[test]
    fn a_sky_that_grows_keeps_the_stars_it_had() {
        let one_line = stars(LINE.0, LINE.1, Some(TEXT));
        assert!(!one_line.is_empty());
        // The same sky has the same stars every time it is drawn.
        assert_eq!(one_line, stars(LINE.0, LINE.1, Some(TEXT)));

        // A line more, and a wider window: every star is where it was.
        for (width, height) in [(LINE.0, LINE.1 + 27.), (LINE.0 + 300., LINE.1 + 270.)] {
            let grown = stars(width, height, Some(TEXT));
            assert!(grown.len() > one_line.len());
            for star in &one_line {
                assert!(grown.contains(star), "{star:?}");
            }
        }
    }

    #[test]
    fn every_star_shows_whole() {
        for (width, height) in [LINE, (333., 121.5), (40., 40.)] {
            for star in stars(width, height, Some(TEXT)) {
                let (x, y) = star.center;
                let reach = star.reach();
                assert!(x - reach >= EDGE && x + reach <= width - EDGE, "{star:?}");
                assert!(y - reach >= EDGE && y + reach <= height - EDGE, "{star:?}");
            }
        }
        // A sky too small for a star has none, and nothing goes wrong.
        assert!(stars(4., 4., Some(TEXT)).is_empty());
        assert!(stars(0., 0., Some(TEXT)).is_empty());
        // Lines of no height at all are not divided by.
        let flat = Lines {
            first: 0.,
            height: 0.,
        };
        assert!(!stars(LINE.0, LINE.1, Some(flat)).is_empty());

        // With no text over it, a sky has its stars wherever they fall:
        // the bright ones are not all at the height of some line.
        let open_sky = stars(600., 400., None);
        let heights: std::collections::BTreeSet<i32> = open_sky
            .iter()
            .filter(|star| star.bright)
            .map(|star| star.center.1 as i32)
            .collect();
        assert!(heights.len() > 20, "{heights:?}");
    }

    #[test]
    fn the_stars_stay_out_of_the_way_of_the_text() {
        let height = TEXT.first * 2. + TEXT.height * 10.;
        let sky = stars(LINE.0, height, Some(TEXT));
        // Enough of them to be a sky, few enough to write over.
        let squares = (LINE.0 / CELL) * (height / CELL);
        let share = sky.len() as f32 / squares;
        assert!((0.3..=0.5).contains(&share), "{share}");

        let (bright, faint): (Vec<&Star>, Vec<&Star>) = sky.iter().partition(|star| star.bright);
        assert!(!bright.is_empty() && bright.len() * 4 < faint.len());
        // The ones without rays are smaller and fainter than a full stop,
        // and none is where one would sit.
        assert!(faint.len() > 100);
        for star in faint {
            assert!(star.radius < 0.9 && star.glow < 0.6, "{star:?}");
            let within = (star.center.1 - TEXT.first).rem_euclid(TEXT.height) / TEXT.height;
            assert!(!(STOPS.0..STOPS.1 - 1e-3).contains(&within), "{star:?}");
        }
        // The ones with rays do not reach into the characters of any line,
        // which take up the middle three fifths of its height.
        for star in bright {
            let (top, bottom) = (star.center.1 - star.reach(), star.center.1 + star.reach());
            for line in 0..10 {
                let line_top = TEXT.first + TEXT.height * line as f32;
                let characters = (line_top + TEXT.height * 0.2, line_top + TEXT.height * 0.8);
                assert!(bottom <= characters.0 || top >= characters.1, "{star:?}");
            }
        }
    }

    #[test]
    fn stars_come_out_in_turn_and_settle_at_their_own_glow() {
        let sky = stars(LINE.0, LINE.1, Some(TEXT));
        let (first, last) = sky.iter().fold((sky[0], sky[0]), |(first, last), star| {
            (
                if star.rises < first.rises {
                    *star
                } else {
                    first
                },
                if star.rises > last.rises { *star } else { last },
            )
        });
        assert!(first.rises < last.rises);
        for star in &sky {
            assert_eq!(star.shine(0.), 0.);
            assert!((star.shine(1.) - star.glow).abs() < 1e-4, "{star:?}");
            // Never brighter than a color can be.
            for step in 0..=20 {
                let shine = star.shine(step as f32 / 20.);
                assert!((0. ..=1.).contains(&shine), "{star:?} at {step}");
            }
        }
        // When the last one's turn comes, the first is already out.
        let turn_of_the_last = last.rises * 0.55;
        assert_eq!(last.shine(turn_of_the_last), 0.);
        assert!(first.shine(turn_of_the_last) > 0.);
    }
}
