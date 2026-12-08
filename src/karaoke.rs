//! Scrolling, karaoke-style lyrics (in the spirit of Spicy Lyrics).
//!
//! - The current line is bright; its words fill left to right as they're sung and lift slightly.
//!   Lines without word timing light up all at once.
//! - Other lines are dimmer the further they are from the current one, fading at the edges.
//! - Instrumental breaks show three dots that fill up over the break.
//! - Scrolling is eased; clicking a line seeks to it.

use crate::lyrics::{Entry, Line, Lyrics, Word, split_words};
use crate::settings::{Drift, DriftMotion};
use crate::theme::{self, TEXT};
use iced::advanced::text::Paragraph as _;
use iced::alignment::Vertical;
use iced::mouse::{self, Cursor};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path};
use iced::widget::text::{Alignment, LineHeight, Shaping, Wrapping};
use iced::{Color, Pixels, Point, Rectangle, Renderer, Size, Theme};
use std::cell::{Cell, OnceCell, RefCell};
use std::time::Instant;

/// Unsung words on the current line, and the brightest other lines.
const UNSUNG_ALPHA: f32 = 0.42;
const NEAR_ALPHA: f32 = 0.32;
const FAR_ALPHA: f32 = 0.12;
/// How far sung words rise, as a fraction of the font size.
const LIFT: f32 = 0.06;
/// Line highlight fade in / out, in seconds.
const FADE_IN_S: f32 = 0.15;
const FADE_OUT_S: f32 = 0.3;
/// Scroll easing time constant, in seconds.
const SCROLL_TAU: f32 = 0.22;
/// Glow rings around lit characters: (radius as a fraction of the font size,
/// number of copies, opacity of each copy at full glow).
const GLOW_RINGS: [(f32, usize, f32); 2] = [(0.045, 8, 0.11), (0.10, 12, 0.045)];
/// Sung words keep this much glow while their line is current...
const AFTERGLOW: f32 = 0.3;
/// ...after the flash fades with this time constant, in seconds.
const AFTERGLOW_TAU: f32 = 0.5;
/// Drifting text: the furthest the words float, with Strength at 100% (a fraction of
/// the font size), on two slow cycles at once (s), in a wave that comes around every so
/// many font sizes along the lyrics.
const DRIFT_MAX: f32 = 0.2;
const DRIFT_S: (f32, f32) = (7.0, 5.0);
const DRIFT_WAVE: f32 = 8.0;

/// Blur: how much the lines furthest from the one being sung blur at most (the radius
/// of a Gaussian blur, as a fraction of the font size), and how many rows away they are
/// by then. The renderer blurs the glyphs (`iced_wgpu::with_text_blur`, Undavi's patch).
const BLUR_MAX: f32 = 0.15;
const BLUR_ROWS: f32 = 3.0;

/// How much (px) a line `away` rows from where the one being sung sits blurs, for text
/// of `size` and a blur setting of `strength` (0..=1).
fn blur_at(strength: f32, away: f32, size: f32) -> f32 {
    strength * BLUR_MAX * size * (away / BLUR_ROWS).clamp(0.0, 1.0)
}

/// The drifting text at lyric time `t`, in waves: how far a word (or letter) at (`x`,
/// `y`) in the lyrics has floated, for text of `size` floating up to `far` px.
fn drift(t: f32, x: f32, y: f32, size: f32, far: f32) -> (f32, f32) {
    use std::f32::consts::TAU;
    let phase = TAU * (x + 0.5 * y) / (size * DRIFT_WAVE);
    (
        0.6 * far * (TAU * t / DRIFT_S.0 + phase).cos(),
        far * (TAU * t / DRIFT_S.1 + phase).sin(),
    )
}

/// The drifting text at lyric time `t`, at random: the same, but each word (or letter)
/// on a course of its own. Two slow cycles each way, at speeds and from starting points
/// of its own (from where it is, so they stay its own as the lyrics scroll), make a
/// smooth path that doesn't repeat soon. It goes no further than [`drift`] (`far` px).
fn wander(t: f32, x: f32, y: f32, far: f32) -> (f32, f32) {
    use std::f32::consts::TAU;
    // Numbers 0..1 of its own: a hash of where it is (to a quarter pixel).
    let seed = ((x * 4.0).round() as i32 as u32).wrapping_mul(0x9E37_79B9)
        ^ ((y * 4.0).round() as i32 as u32).wrapping_mul(0x85EB_CA6B);
    let unit = |k: u32| {
        let mut h = seed ^ k.wrapping_mul(0xC2B2_AE35);
        h ^= h >> 16;
        h = h.wrapping_mul(0x7FEB_352D);
        h ^= h >> 15;
        h = h.wrapping_mul(0x846C_A68B);
        h ^= h >> 16;
        h as f32 / u32::MAX as f32
    };
    // A cycle of about `period` seconds (0.7 to 1.3 times it), from a start of its own.
    let cycle = |k: u32, period: f32| {
        let speed = TAU / (period * (0.7 + 0.6 * unit(k)));
        (t * speed + TAU * unit(k + 1)).sin()
    };
    (
        0.6 * far * 0.5 * (cycle(0, DRIFT_S.0) + cycle(2, 1.7 * DRIFT_S.0)),
        far * 0.5 * (cycle(4, DRIFT_S.1) + cycle(6, 1.7 * DRIFT_S.1)),
    )
}

/// One piece of text to draw: content, position, opacity, glow strength (0..=1).
struct Piece<'s> {
    text: &'s str,
    at: Point,
    alpha: f32,
    glow: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Placement {
    /// A few centered lines above the bars.
    Strip,
    /// A tall, left-aligned column beside the bars.
    Column,
}

pub struct LyricsView<'a, M> {
    pub lyrics: &'a Lyrics,
    /// Lyrics time in seconds (playback position plus the user's offset).
    pub time: f32,
    /// Playback progress 0..=1, used to scroll unsynced lyrics.
    pub progress: Option<f32>,
    pub placement: Placement,
    pub font_size: f32,
    /// Strength of the glow on lit characters, 0 (off) and up: 1 is the Glow setting
    /// at full, and the beat glow adds to it.
    pub glow: f32,
    /// How opaque it all is, 0..=1.
    pub opacity: f32,
    /// How much the lines away from the one being sung blur, 0..=1 (see [`BLUR_MAX`]).
    pub blur: f32,
    /// Whether the words, or each letter, float gently.
    pub drift: Drift,
    /// How: in waves, or each on its own.
    pub drift_motion: DriftMotion,
    /// How far, 0..=1 of the furthest they go (see [`DRIFT_MAX`]).
    pub drift_strength: f32,
    /// Fill words as they're sung; `false` lights whole lines, ignoring word timing.
    pub word_sync: bool,
    pub on_seek: fn(f32) -> M,
}

#[derive(Default)]
pub struct State {
    layout: RefCell<Option<Laid>>,
    scroll: Cell<f32>,
    last_draw: Cell<Option<Instant>>,
}

/// Word positions, computed once per (lyrics, width, size).
struct Laid {
    key: (usize, u32, u32),
    items: Vec<Item>,
    total: f32,
}

struct Item {
    y: f32,
    height: f32,
    /// (word index, x, y within the item, width)
    words: Vec<(usize, f32, f32, f32)>,
    /// Text pieces for plain lyrics (synced lines use their `Line::words`).
    plain: Vec<String>,
    /// Each word's letters (see [`LyricsView::letter_spans`]), worked out the first
    /// time they're needed.
    letters: OnceCell<Vec<Vec<Span>>>,
}

/// A letter of a word: its bytes in it, and where it starts and ends across it.
type Span = (usize, usize, f32, f32);

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    // A zero-width or infinite edge (inf - inf is NaN) acts as a plain step.
    let span = e1 - e0;
    if span.is_nan() || span <= 0.0 {
        return if x >= e1 { 1.0 } else { 0.0 };
    }
    let t = ((x - e0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl<M> LyricsView<'_, M> {
    fn font(&self) -> iced::Font {
        theme::INTER_SEMIBOLD
    }

    fn row_height(&self) -> f32 {
        self.font_size * 1.3
    }

    fn gap(&self) -> f32 {
        match self.placement {
            Placement::Strip => self.font_size * 0.35,
            Placement::Column => self.font_size * 0.55,
        }
    }

    fn measure(&self, s: &str) -> f32 {
        let paragraph = <Renderer as iced::advanced::text::Renderer>::Paragraph::with_text(
            iced::advanced::Text {
                content: s,
                bounds: Size::INFINITE,
                size: Pixels(self.font_size),
                line_height: LineHeight::default(),
                font: self.font(),
                align_x: Alignment::Left,
                align_y: Vertical::Top,
                shaping: Shaping::Advanced,
                wrapping: Wrapping::None,
            },
        );
        paragraph.min_bounds().width
    }

    fn layout(&self, width: f32) -> Laid {
        let space = (self.measure("a b") - self.measure("ab")).max(self.font_size * 0.2);
        let row_h = self.row_height();
        let gap = self.gap();
        let center = self.placement == Placement::Strip;

        let place = |pieces: &[&str]| -> (Vec<(usize, f32, f32, f32)>, f32) {
            // Greedy wrap into rows.
            let mut rows: Vec<Vec<(usize, f32)>> = Vec::new();
            let mut row_w: Vec<f32> = Vec::new();
            let (mut row, mut cur) = (Vec::new(), 0.0);
            for (i, piece) in pieces.iter().enumerate() {
                let w = self.measure(piece.trim());
                let needed = if cur > 0.0 { cur + space + w } else { w };
                if needed > width && cur > 0.0 {
                    rows.push(std::mem::take(&mut row));
                    row_w.push(cur);
                    cur = w;
                } else {
                    cur = needed;
                }
                row.push((i, w));
            }
            rows.push(row);
            row_w.push(cur);
            let mut out = Vec::new();
            for (r, (row, w)) in rows.iter().zip(&row_w).enumerate() {
                let mut x = if center { (width - w) / 2.0 } else { 0.0 };
                for &(i, ww) in row {
                    out.push((i, x, r as f32 * row_h, ww));
                    x += ww + space;
                }
            }
            (out, rows.len() as f32 * row_h)
        };

        let mut items = Vec::new();
        let mut y = 0.0;
        match self.lyrics {
            Lyrics::Synced { entries, .. } => {
                for e in entries {
                    let (words, height) = match e {
                        Entry::Line(l) => {
                            let pieces: Vec<&str> =
                                l.words.iter().map(|w| w.text.as_str()).collect();
                            place(&pieces)
                        }
                        Entry::Interlude { .. } => (Vec::new(), row_h),
                    };
                    items.push(Item {
                        y,
                        height,
                        words,
                        plain: Vec::new(),
                        letters: OnceCell::new(),
                    });
                    y += height + gap;
                }
            }
            Lyrics::Plain { lines, .. } => {
                for line in lines {
                    let plain = split_words(line);
                    let pieces: Vec<&str> = plain.iter().map(String::as_str).collect();
                    let (words, height) = if plain.is_empty() {
                        (Vec::new(), row_h * 0.5)
                    } else {
                        place(&pieces)
                    };
                    items.push(Item {
                        y,
                        height,
                        words,
                        plain,
                        letters: OnceCell::new(),
                    });
                    y += height + gap;
                }
            }
            Lyrics::Instrumental => {}
        }
        Laid {
            key: (0, 0, 0),
            items,
            total: y,
        }
    }

    fn key(&self, width: f32) -> (usize, u32, u32) {
        (
            self.lyrics as *const Lyrics as usize,
            width.to_bits(),
            self.font_size.to_bits(),
        )
    }

    fn entries(&self) -> &[Entry] {
        match self.lyrics {
            Lyrics::Synced { entries, .. } => entries,
            _ => &[],
        }
    }

    /// Where the view should be scrolled to right now.
    /// Where (down from the top) the middle of the line being sung settles.
    fn anchor(&self, height: f32) -> f32 {
        match self.placement {
            Placement::Strip => height / 2.0,
            Placement::Column => height * 0.38,
        }
    }

    /// Where each letter of `label` is in it, measured.
    fn letter_spans(&self, label: &str) -> Vec<Span> {
        let bounds: Vec<usize> = (label.char_indices().map(|(b, _)| b))
            .chain([label.len()])
            .collect();
        let offsets: Vec<f32> = (bounds.iter())
            .map(|&b| {
                if b == 0 {
                    0.0
                } else {
                    self.measure(&label[..b])
                }
            })
            .collect();
        (bounds.windows(2).zip(offsets.windows(2)))
            .map(|(b, x)| (b[0], b[1], x[0], x[1]))
            .collect()
    }

    /// The letters of each word of an item (the `k`th word's text is `word(k)`).
    fn item_letters<'i>(&self, item: &'i Item, word: impl Fn(usize) -> &'i str) -> &'i [Vec<Span>] {
        item.letters.get_or_init(|| {
            (item.words.iter())
                .map(|&(k, ..)| self.letter_spans(word(k).trim()))
                .collect()
        })
    }

    fn target_scroll(&self, laid: &Laid, height: f32) -> f32 {
        match self.lyrics {
            Lyrics::Synced { entries, .. } => {
                let i = Lyrics::active(entries, self.time).unwrap_or(0);
                let Some(item) = laid.items.get(i) else {
                    return 0.0;
                };
                item.y + item.height / 2.0 - self.anchor(height)
            }
            _ => {
                let p = self.progress.unwrap_or(0.0);
                (laid.total - height * 0.6).max(0.0) * p - height * 0.15
            }
        }
    }

    /// How far `word` is filled (0..=1) and when it stops being sung. Without word
    /// timing, or with word sync turned off, the whole line lights up together (it
    /// still eases in with the line's activeness).
    fn word_fill(&self, line: &Line, word: &Word) -> (f32, f32) {
        if line.word_synced && self.word_sync {
            let p = ((self.time - word.start) / (word.end - word.start).max(0.01)).clamp(0.0, 1.0);
            (p, word.end)
        } else {
            (if self.time >= line.start { 1.0 } else { 0.0 }, line.end)
        }
    }

    /// How "lit" entry `i` is: 1 while it's the current one, easing in and out.
    fn activeness(&self, i: usize) -> f32 {
        let entries = self.entries();
        let Some(e) = entries.get(i) else { return 0.0 };
        let start = e.start();
        let until = entries
            .get(i + 1)
            .map(|n| n.start())
            .unwrap_or(f32::INFINITY);
        let t = self.time;
        // The last entry has no next one, so it stays lit.
        let fade_out = if until.is_finite() {
            1.0 - smoothstep(until, until + FADE_OUT_S, t)
        } else {
            1.0
        };
        smoothstep(start, start + FADE_IN_S, t) * fade_out
    }
}

impl<M> canvas::Program<M> for LyricsView<'_, M> {
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &Event,
        bounds: Rectangle,
        cursor: Cursor,
    ) -> Option<Action<M>> {
        let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event else {
            return None;
        };
        let p = cursor.position_in(bounds)?;
        let entries = self.entries();
        let layout = state.layout.borrow();
        let laid = layout.as_ref()?;
        let y = p.y + state.scroll.get();
        let i = laid
            .items
            .iter()
            .position(|it| y >= it.y && y <= it.y + it.height)?;
        match entries.get(i)? {
            Entry::Line(l) => Some(Action::publish((self.on_seek)(l.start)).and_capture()),
            Entry::Interlude { .. } => None,
        }
    }

    fn draw(
        &self,
        state: &State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);

        // (Re)layout only when the lyrics, width or size change.
        let key = self.key(w);
        let fresh = state.layout.borrow().as_ref().is_none_or(|l| l.key != key);
        if fresh {
            let mut laid = self.layout(w);
            laid.key = key;
            *state.layout.borrow_mut() = Some(laid);
        }
        let layout = state.layout.borrow();
        let Some(laid) = layout.as_ref() else {
            return vec![frame.into_geometry()];
        };

        // Eased scroll toward the current line; jump on seeks and fresh layouts.
        let now = Instant::now();
        let dt = state
            .last_draw
            .get()
            .map(|t| (now - t).as_secs_f32())
            .unwrap_or(1.0)
            .min(0.25);
        state.last_draw.set(Some(now));
        let target = self.target_scroll(laid, h);
        let mut scroll = state.scroll.get();
        if fresh || (target - scroll).abs() > h * 2.5 {
            scroll = target;
        } else {
            scroll += (target - scroll) * (1.0 - (-dt / SCROLL_TAU).exp());
        }
        state.scroll.set(scroll);

        let size = self.font_size;
        let fade = h * if self.placement == Placement::Strip {
            0.3
        } else {
            0.2
        };
        let active = Lyrics::active(self.entries(), self.time);
        let text = |content: &str, at: Point, color: Color| canvas::Text {
            content: content.to_string(),
            position: at,
            color,
            size: Pixels(size),
            font: self.font(),
            align_x: Alignment::Left,
            align_y: Vertical::Top,
            shaping: Shaping::Advanced,
            ..canvas::Text::default()
        };

        let row_h = self.row_height();
        // Drifting text: where a word or letter (at its place in the lyrics) has floated
        // to. Letters float on their own; a word's letters together.
        let far = DRIFT_MAX * self.drift_strength * size;
        let float = |x: f32, y: f32| match (self.drift, self.drift_motion) {
            (Drift::Off, _) => (0.0, 0.0),
            (_, DriftMotion::Waves) => drift(self.time, x, y, size, far),
            (_, DriftMotion::Random) => wander(self.time, x, y, far),
        };
        let letters = self.drift == Drift::Letters;
        // Text, sharp or blurred by `blur` px.
        let put = |frame: &mut Frame, content: &str, at: Point, a: f32, blur: f32| {
            let piece = text(content, at, Color { a, ..TEXT });
            iced_wgpu::with_text_blur(blur, || frame.fill_text(piece));
        };
        let anchor = self.anchor(h);
        for (i, item) in laid.items.iter().enumerate() {
            let top = item.y - scroll;
            if top > h || top + item.height < 0.0 {
                continue;
            }
            let mid = top + item.height / 2.0;
            // Lines fade out toward the top and bottom. In the tall column, each row of a
            // line by where it is, so one that runs past an edge fades out row by row
            // rather than being cut off; the strip fades whole lines (the one being sung
            // is never dimmed there).
            let edge_at = |row_y: f32| {
                let at = match self.placement {
                    Placement::Column => top + row_y + row_h / 2.0,
                    Placement::Strip => mid,
                };
                smoothstep(0.0, fade, at) * smoothstep(0.0, fade, h - at) * self.opacity
            };
            // (The most any row of it shows.)
            let rows = (item.height / row_h).round().max(1.0) as usize;
            let edge = (0..rows)
                .map(|r| edge_at(r as f32 * row_h))
                .fold(0.0, f32::max);
            if edge <= 0.01 {
                continue;
            }
            // Blurred by how far it is from where the line being sung sits (that one stays
            // sharp); lyrics without timing have none, so they don't blur.
            let blur = match self.lyrics {
                Lyrics::Synced { .. } if self.blur > 0.0 => {
                    let away = ((mid - anchor).abs() - item.height / 2.0).max(0.0) / row_h;
                    blur_at(self.blur, away, size)
                }
                _ => 0.0,
            };
            let distance = active.map(|a| a.abs_diff(i)).unwrap_or(i + 1);
            let resting = match (self.placement, distance) {
                (_, 0) | (_, 1) => NEAR_ALPHA,
                (Placement::Strip, _) => NEAR_ALPHA * 0.6,
                (Placement::Column, d) => (NEAR_ALPHA * 0.8f32.powi(d as i32 - 1)).max(FAR_ALPHA),
            };

            match self.lyrics {
                Lyrics::Plain { .. } => {
                    let spans = letters.then(|| self.item_letters(item, |k| &item.plain[k]));
                    for (wi, &(k, x, y, ww)) in item.words.iter().enumerate() {
                        let a = 0.7 * edge_at(y);
                        let label = item.plain[k].trim();
                        let whole = [(0, label.len(), 0.0, ww)];
                        let parts = spans.map_or(&whole[..], |s| &s[wi]);
                        for &(b0, b1, x0, _) in parts {
                            let (dx, dy) = float(x + x0, item.y + y);
                            let at = Point::new(x + x0 + dx, top + y + dy);
                            frame.fill_text(text(&label[b0..b1], at, Color { a, ..TEXT }));
                        }
                    }
                }
                Lyrics::Synced { entries, .. } => match &entries[i] {
                    Entry::Line(line) => {
                        let lit = self.activeness(i);
                        let mut pieces: Vec<Piece<'_>> = Vec::new();
                        let word_text = |k: usize| line.words[k].text.as_str();
                        let spans = letters.then(|| self.item_letters(item, word_text));
                        for (wi, &(k, x, y, ww)) in item.words.iter().enumerate() {
                            let edge = edge_at(y);
                            let word = &line.words[k];
                            let (p, end) = self.word_fill(line, word);
                            let label = word.text.trim();
                            let lift = LIFT * size * lit * (1.0 - (1.0 - p).powi(2));
                            let dim = edge * (resting + (UNSUNG_ALPHA - resting) * lit);
                            let bright = edge * (resting + (1.0 - resting) * lit);
                            // Full glow while being sung, then an afterglow that settles.
                            let since = self.time - end;
                            let word_glow = if since <= 0.0 {
                                1.0
                            } else {
                                AFTERGLOW + (1.0 - AFTERGLOW) * (-since / AFTERGLOW_TAU).exp()
                            } * lit
                                * edge;
                            // How far it's filled. Canvas clipping doesn't apply to text, so
                            // a word being filled is drawn letter by letter, each brightening
                            // as the fill passes; so is every word when letters float.
                            let filled = if lit <= 0.001 { 0.0 } else { p };
                            let whole = [(0, label.len(), 0.0, ww)];
                            let measured;
                            let parts: &[Span] = match spans {
                                Some(s) => &s[wi],
                                None if filled > 0.0 && filled < 1.0 => {
                                    measured = self.letter_spans(label);
                                    &measured
                                }
                                None => &whole,
                            };
                            for &(b0, b1, x0, x1) in parts {
                                let lit_part = if filled >= 1.0 {
                                    1.0
                                } else {
                                    ((ww * filled - x0) / (x1 - x0).max(0.5)).clamp(0.0, 1.0)
                                };
                                let (dx, dy) = float(if letters { x + x0 } else { x }, item.y + y);
                                pieces.push(Piece {
                                    text: &label[b0..b1],
                                    at: Point::new(x + x0 + dx, top + y - lift + dy),
                                    alpha: dim + (bright - dim) * lit_part,
                                    glow: word_glow * lit_part,
                                });
                            }
                        }
                        // Glow first, underneath: soft copies in rings around each lit piece.
                        if self.glow > 0.0 {
                            for piece in pieces.iter().filter(|pc| pc.glow > 0.01) {
                                for (radius, copies, opacity) in GLOW_RINGS {
                                    let r = radius * size;
                                    let a = opacity * piece.glow * self.glow;
                                    for c in 0..copies {
                                        let angle =
                                            std::f32::consts::TAU * c as f32 / copies as f32;
                                        let at = Point::new(
                                            piece.at.x + r * angle.cos(),
                                            piece.at.y + r * angle.sin(),
                                        );
                                        frame.fill_text(text(piece.text, at, Color { a, ..TEXT }));
                                    }
                                }
                            }
                        }
                        for piece in &pieces {
                            put(&mut frame, piece.text, piece.at, piece.alpha, blur);
                        }
                    }
                    Entry::Interlude { start, end } => {
                        let lit = self.activeness(i);
                        if lit <= 0.01 {
                            continue;
                        }
                        let p = ((self.time - start) / (end - start).max(0.01)).clamp(0.0, 1.0);
                        let breathe = 1.0 + 0.08 * (std::f32::consts::TAU * self.time / 1.4).sin();
                        let closing = ((end - self.time) / 0.35).clamp(0.0, 1.0);
                        let r = size * 0.17 * breathe * closing;
                        let step = size * 0.55;
                        let x0 = match self.placement {
                            Placement::Strip => w / 2.0 - step,
                            Placement::Column => r.max(size * 0.17),
                        };
                        for k in 0..3 {
                            let fill = (p * 3.0 - k as f32).clamp(0.0, 1.0);
                            let a = edge * lit * (0.3 + 0.7 * fill);
                            frame.fill(
                                &Path::circle(Point::new(x0 + k as f32 * step, mid), r),
                                Color { a, ..TEXT },
                            );
                        }
                    }
                },
                Lyrics::Instrumental => {}
            }
        }

        // Credit the source in the tall layout.
        if self.placement == Placement::Column
            && let Lyrics::Synced {
                source: crate::lyrics::Source::Lrclib,
                ..
            }
            | Lyrics::Plain {
                source: crate::lyrics::Source::Lrclib,
                ..
            } = self.lyrics
        {
            frame.fill_text(canvas::Text {
                content: "Lyrics from LRCLIB".into(),
                position: Point::new(0.0, h - 14.0),
                color: Color { a: 0.35, ..TEXT },
                size: Pixels(11.0),
                font: theme::INTER,
                align_y: Vertical::Top,
                ..canvas::Text::default()
            });
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &State,
        bounds: Rectangle,
        cursor: Cursor,
    ) -> mouse::Interaction {
        let Some(p) = cursor.position_in(bounds) else {
            return mouse::Interaction::default();
        };
        let layout = state.layout.borrow();
        let Some(laid) = layout.as_ref() else {
            return mouse::Interaction::default();
        };
        let y = p.y + state.scroll.get();
        let over_line = laid
            .items
            .iter()
            .zip(self.entries())
            .any(|(it, e)| matches!(e, Entry::Line(_)) && y >= it.y && y <= it.y + it.height);
        if over_line {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::parse_lrc;

    fn view(lyrics: &Lyrics, time: f32) -> LyricsView<'_, f32> {
        LyricsView {
            lyrics,
            time,
            progress: None,
            placement: Placement::Column,
            font_size: 28.0,
            glow: 0.5,
            opacity: 1.0,
            blur: 0.0,
            drift: Drift::Off,
            drift_motion: DriftMotion::Waves,
            drift_strength: 0.35,
            word_sync: true,
            on_seek: |t| t,
        }
    }

    #[test]
    fn lines_blur_more_the_further_they_are_from_the_one_sung() {
        let size = 30.0;
        assert_eq!(blur_at(1.0, 0.0, size), 0.0);
        assert!(blur_at(1.0, 1.0, size) < blur_at(1.0, 2.0, size));
        // As far as it goes from three rows on, and nothing with the setting at 0.
        assert_eq!(blur_at(1.0, 3.0, size), blur_at(1.0, 9.0, size));
        assert!((blur_at(1.0, 3.0, size) - BLUR_MAX * size).abs() < 1e-4);
        assert_eq!(blur_at(0.0, 9.0, size), 0.0);
    }

    #[test]
    fn a_words_letters_cover_it_in_order() {
        let lyrics = Lyrics::Instrumental;
        let v = view(&lyrics, 0.0);
        let spans = v.letter_spans("glide");
        let letters: String = spans.iter().map(|&(a, b, ..)| &"glide"[a..b]).collect();
        assert_eq!(letters, "glide");
        assert!(
            spans
                .windows(2)
                .all(|w| w[0].3 == w[1].2 && w[0].2 < w[1].2)
        );
        assert!((spans.last().unwrap().3 - v.measure("glide")).abs() < 1e-3);
    }

    #[test]
    fn random_drift_is_smooth_its_own_and_no_further() {
        let size = 30.0;
        let far = 0.35 * DRIFT_MAX * size;
        for k in 0..400 {
            let t = k as f32 * 0.05;
            let (dx, dy) = wander(t, 37.0 * k as f32, 11.0, far);
            assert!(
                dx.abs() <= 0.6 * far + 1e-4 && dy.abs() <= far + 1e-4,
                "{dx} {dy}"
            );
            // Smooth: a frame later, it's barely moved.
            let (nx, ny) = wander(t + 1.0 / 60.0, 37.0 * k as f32, 11.0, far);
            assert!((nx - dx).abs() < 0.05 && (ny - dy).abs() < 0.05);
        }
        // The same place, the same course; neighbors, courses of their own.
        assert_eq!(wander(3.0, 100.0, 40.0, far), wander(3.0, 100.0, 40.0, far));
        let here = wander(3.0, 100.0, 40.0, far);
        let next = wander(3.0, 118.0, 40.0, far);
        assert!((here.0 - next.0).abs() + (here.1 - next.1).abs() > 0.01);
    }

    #[test]
    fn drifting_words_float_a_little_and_not_all_alike() {
        let size = 30.0;
        let far = 0.35 * DRIFT_MAX * size;
        for k in 0..200 {
            let (dx, dy) = drift(k as f32 * 0.1, 40.0 * k as f32, 0.0, size, far);
            assert!(dx.abs() <= far && dy.abs() <= far, "{dx} {dy}");
        }
        // It moves, and words along a line are at different points of the wave.
        let at = |t, x| drift(t, x, 0.0, size, far);
        assert_ne!(at(0.0, 0.0), at(1.0, 0.0));
        assert_ne!(at(0.0, 0.0), at(0.0, 3.0 * size));
        // Stronger, further.
        let strong = drift(1.0, 0.0, 0.0, size, 2.0 * far);
        assert!((strong.1 - 2.0 * at(1.0, 0.0).1).abs() < 1e-4);
    }

    #[test]
    fn last_line_lights_up() {
        let lyrics = Lyrics::Synced {
            entries: parse_lrc("[00:01.00]first\n[00:03.00]second\n[00:05.00]last"),
            source: crate::lyrics::Source::Lrclib,
        };
        let last = view(&lyrics, 0.0).entries().len() - 1;
        let lit = |t: f32| view(&lyrics, t).activeness(last);
        assert_eq!(lit(4.0), 0.0);
        assert_eq!(lit(6.0), 1.0);
        assert_eq!(lit(500.0), 1.0);
        // Earlier lines still fade out when the next one starts.
        assert_eq!(view(&lyrics, 6.0).activeness(last - 1), 0.0);
    }

    #[test]
    fn word_sync_off_lights_whole_lines() {
        let entries = parse_lrc("[00:01.00]<00:01.00>one <00:02.00>two\n[00:04.00]next");
        let line = entries
            .iter()
            .find_map(|e| match e {
                Entry::Line(l) if l.word_synced => Some(l.clone()),
                _ => None,
            })
            .expect("a word-synced line");
        let lyrics = Lyrics::Synced {
            entries,
            source: crate::lyrics::Source::Lrclib,
        };
        let second = &line.words[1];
        // Word by word: halfway through "one", "two" hasn't started.
        let by_word = view(&lyrics, 1.5);
        assert_eq!(by_word.word_fill(&line, second).0, 0.0);
        // Line sync: every word is lit as soon as the line starts.
        let mut whole = view(&lyrics, 1.5);
        whole.word_sync = false;
        assert_eq!(whole.word_fill(&line, &line.words[0]), (1.0, line.end));
        assert_eq!(whole.word_fill(&line, second), (1.0, line.end));
    }

    #[test]
    fn smoothstep_never_returns_nan() {
        assert_eq!(smoothstep(f32::INFINITY, f32::INFINITY, 3.0), 0.0);
        assert_eq!(smoothstep(2.0, 2.0, 3.0), 1.0);
        assert_eq!(smoothstep(0.0, 1.0, 0.5), 0.5);
    }
}
