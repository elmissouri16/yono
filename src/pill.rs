//! The floating pill: proof that Yono is listening. It never takes focus or clicks.

use std::time::Duration;

use rune::tok::{motion, type_};
use rune::{Color, Cx, El, Live, OverlayHandle, Transition, Tx, col, el, oklch, oklcha, row, text};

use crate::mic::Loudness;

/// Room for a message and the shadow. The pill itself is mostly much smaller.
pub const SIZE: (f32, f32) = (420.0, 72.0);

/// Between the overlay's upper edge and the pill, for the shadow.
const ABOVE: f32 = 8.0;

const BARS: usize = 13;
const CENTRE: usize = BARS / 2;
const BAR_WIDTH: f32 = 3.0;
const BAR_HEIGHT: f32 = 18.0;
/// A resting bar is a dot.
const REST: f32 = BAR_WIDTH / BAR_HEIGHT;
const TICK: f64 = 1.0 / 30.0;
const NOTICE: f64 = 3.0;
const EXIT: Duration = Duration::from_millis(220);

/// The one bright colour in Yono, the sky of the app icon: your voice.
pub const VOICE: (f32, f32, f32) = (0.82, 0.137, 195.0);

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Mode {
    #[default]
    Hidden,
    /// The microphone is still opening: bars at rest, so nobody speaks too early.
    Opening,
    Listening { hands_free: bool },
    Transcribing,
    Notice(String),
}

pub struct Pill {
    pub mode: Mode,
    pub loudness: Loudness,
    /// Recent loudness, newest first. The newest draws in the centre and older ones move outward.
    heard: [f32; CENTRE + 1],
    bars: [Live<f32>; BARS],
    next_tick: f64,
    since: f64,
    handle: Option<OverlayHandle<Pill>>,
}

impl Default for Pill {
    fn default() -> Self {
        Self {
            mode: Mode::Hidden,
            loudness: Loudness::default(),
            heard: [0.0; CENTRE + 1],
            bars: std::array::from_fn(|_| Live::new(REST)),
            next_tick: 0.0,
            since: 0.0,
            handle: None,
        }
    }
}

impl Pill {
    pub fn attach(&mut self, handle: OverlayHandle<Pill>) {
        self.handle = Some(handle);
    }

    pub fn set(&mut self, mode: Mode, tx: &mut Tx) {
        if self.mode == mode {
            return;
        }
        if !matches!((&self.mode, &mode), (Mode::Listening { .. }, Mode::Listening { .. })) {
            self.heard = [0.0; CENTRE + 1];
        }
        self.since = tx.clock();
        self.next_tick = self.since;
        let hide = mode == Mode::Hidden;
        self.mode = mode;
        if let Some(handle) = &self.handle {
            if hide { handle.fade_out(EXIT) } else { handle.show() }
        }
        tx.request_poll();
    }

    /// Bar heights for this instant.
    fn heights(&self, now: f64) -> [f32; BARS] {
        std::array::from_fn(|i| {
            let out = i.abs_diff(CENTRE);
            let level = match self.mode {
                // Quieter towards the ends, so the shape reads as one voice.
                Mode::Listening { .. } => self.heard[out] * (1.0 - 0.45 * out as f32 / CENTRE as f32),
                // One soft crest travelling left to right.
                Mode::Transcribing => {
                    let crest = (((now - self.since) * 1.5).fract() as f32 * 1.6 - 0.3) * BARS as f32;
                    0.42 * (-(i as f32 - crest).powi(2) / 7.0).exp()
                }
                _ => 0.0,
            };
            REST + (1.0 - REST) * level
        })
    }

    #[cfg(test)]
    fn hear(&mut self, levels: &[f32]) {
        for &l in levels {
            self.push(l);
        }
    }

    fn push(&mut self, level: f32) {
        self.heard.rotate_right(1);
        self.heard[0] = level;
    }

    fn draw_bars(&self, now: f64) {
        for (bar, h) in self.bars.iter().zip(self.heights(now)) {
            bar.set(h);
        }
    }

    /// A still picture for `--scene`.
    pub fn pose(&mut self, mode: Mode) {
        self.mode = mode;
        self.heard = [0.95, 0.7, 0.88, 0.5, 0.72, 0.4, 0.3];
        self.next_tick = f64::INFINITY;
        self.draw_bars(0.33);
    }
}

pub fn poll(p: &mut Pill, now: f64, tx: &mut Tx) -> bool {
    match p.mode {
        Mode::Listening { .. } | Mode::Transcribing | Mode::Opening => {
            if now >= p.next_tick {
                p.push(p.loudness.get());
                p.draw_bars(now);
                p.next_tick = now + TICK;
            }
            tx.wake_at(p.next_tick);
            false
        }
        Mode::Notice(_) if p.next_tick.is_finite() => {
            if now - p.since >= NOTICE {
                p.set(Mode::Hidden, tx);
                return true;
            }
            tx.wake_at(p.since + NOTICE);
            false
        }
        _ => false,
    }
}

fn voice() -> Color {
    oklch(VOICE.0, VOICE.1, VOICE.2)
}

pub fn view(p: &Pill, _: &mut Cx<Pill>) -> El {
    let ink = oklch(0.97, 0.006, 220.0);
    let quiet = oklch(0.74, 0.02, 250.0);
    let bars = |color: Color| {
        p.bars.iter().enumerate().fold(row().key("bars").h(BAR_HEIGHT).gap(3.0).center_y(), |r, (i, h)| {
            r.child(
                el().key(format!("bar-{i}"))
                    .size(BAR_WIDTH, BAR_HEIGHT)
                    .radius(BAR_WIDTH / 2.0)
                    .fill(color)
                    .live_h_frac(h.smooth(motion::SNAPPY)),
            )
        })
    };
    let (label, content) = match &p.mode {
        Mode::Hidden => return col().w_full().h_full(),
        Mode::Opening => ("Starting the microphone".to_owned(), bars(quiet)),
        Mode::Listening { .. } => ("Listening".to_owned(), bars(voice())),
        Mode::Transcribing => ("Transcribing".to_owned(), bars(quiet)),
        Mode::Notice(message) => {
            (message.clone(), text(message.clone()).key("notice").font(type_::LABEL).color(ink).max_w(SIZE.0 - 72.0).wrap())
        }
    };
    let pill = row()
        .key("pill")
        .role("status")
        .label(label)
        .min_h(30.0)
        .px(14.0)
        .py(6.0)
        .center()
        .radius(15.0)
        .fill(oklch(0.205, 0.03, 262.0))
        .border(1.0, oklch(0.36, 0.035, 255.0))
        .shadow(3.0, 10.0, oklcha(0.0, 0.0, 0.0, 0.32))
        .motion(motion::SNAPPY)
        .transition(Transition::scale(0.86))
        .child(content);
    col().w_full().h_full().pt(ABOVE).items_center().child(pill)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_rest_as_dots_and_grow_from_the_centre() {
        let mut p = Pill { mode: Mode::Listening { hands_free: false }, ..Pill::default() };
        assert!(p.heights(0.0).iter().all(|&h| h == REST));
        p.hear(&[1.0]);
        let h = p.heights(0.0);
        assert_eq!(h[CENTRE], 1.0);
        assert_eq!(h[0], REST);
        p.hear(&[0.0; CENTRE]);
        let h = p.heights(0.0);
        assert_eq!(h[CENTRE], REST);
        assert!(h[0] > REST && h[0] == h[BARS - 1], "the same word reaches both ends together");
    }

    #[test]
    fn every_height_stays_inside_the_pill() {
        let mut p = Pill::default();
        p.hear(&[1.0; BARS]);
        for mode in [Mode::Opening, Mode::Listening { hands_free: true }, Mode::Transcribing] {
            p.mode = mode;
            for t in 0..200 {
                assert!(p.heights(f64::from(t) / 60.0).iter().all(|h| (REST..=1.0).contains(h)));
            }
        }
    }
}
