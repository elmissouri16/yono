//! What a press, a release and a finished transcription mean. No clocks, devices or windows here:
//! callers pass the time in and carry out the effects that come back.

use crate::text::{Edit, Style};

/// A press shorter than this is a tap: recording goes on until the next press.
pub const TAP: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    /// `hands_free`: the key is up and the next press stops.
    Recording { hands_free: bool },
    Transcribing,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub take: u64,
    pub language: String,
    /// All of it, with all its punctuation.
    pub text: String,
    /// How it is written in this app.
    pub style: Style,
    /// What is left to do at the cursor.
    pub edit: Edit,
    /// The rest was typed along the way.
    pub typed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Press,
    Release,
    Cancel,
    /// The microphone never opened.
    MicFailed,
    /// The microphone went away in the middle.
    MicLost,
    /// Take `job` became text, or nothing worth pasting.
    Heard { job: u64, said: Option<Said> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Start,
    /// Stop the microphone and transcribe what it heard as `job`.
    Transcribe { job: u64 },
    /// Stop the microphone and drop what it heard.
    Discard,
    Insert(Said),
    NothingHeard,
}

#[derive(Clone, Copy, Debug)]
struct Take {
    pressed_at: f64,
    hands_free: bool,
}

#[derive(Debug, Default)]
pub struct Session {
    take: Option<Take>,
    pending: Vec<u64>,
    jobs: u64,
}

impl Session {
    pub fn status(&self) -> Status {
        match self.take {
            Some(t) => Status::Recording { hands_free: t.hands_free },
            None if self.pending.is_empty() => Status::Idle,
            None => Status::Transcribing,
        }
    }

    pub fn step(&mut self, input: Input, now: f64) -> Option<Effect> {
        match input {
            Input::Press => match self.take {
                None => {
                    self.take = Some(Take { pressed_at: now, hands_free: false });
                    Some(Effect::Start)
                }
                Some(t) if t.hands_free => Some(self.finish()),
                Some(_) => None, // key repeat
            },
            Input::Release => {
                let t = self.take.as_mut().filter(|t| !t.hands_free)?;
                if now - t.pressed_at < TAP {
                    t.hands_free = true;
                    return None;
                }
                Some(self.finish())
            }
            Input::Cancel => {
                self.pending.clear();
                self.take.take().map(|_| Effect::Discard)
            }
            Input::MicLost => self.take.is_some().then(|| self.finish()),
            Input::MicFailed => self.take.take().map(|_| Effect::Discard),
            Input::Heard { job, said } => {
                // A cancelled job is no longer pending, so its late answer goes nowhere.
                let i = self.pending.iter().position(|&j| j == job)?;
                self.pending.remove(i);
                Some(said.map_or(Effect::NothingHeard, Effect::Insert))
            }
        }
    }

    fn finish(&mut self) -> Effect {
        self.take = None;
        self.jobs += 1;
        self.pending.push(self.jobs);
        Effect::Transcribe { job: self.jobs }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Said {
        Said { text: text.into(), ..Said::default() }
    }

    fn heard(job: u64, text: &str) -> Input {
        Input::Heard { job, said: Some(said(text)) }
    }

    #[test]
    fn holding_records_until_release() {
        let mut s = Session::default();
        assert_eq!(s.step(Input::Press, 0.0), Some(Effect::Start));
        assert_eq!(s.step(Input::Press, 0.5), None, "key repeat changes nothing");
        assert_eq!(s.step(Input::Release, 2.0), Some(Effect::Transcribe { job: 1 }));
        assert_eq!(s.status(), Status::Transcribing);
        assert_eq!(s.step(heard(1, "hi"), 2.1), Some(Effect::Insert(said("hi"))));
        assert_eq!(s.status(), Status::Idle);
    }

    #[test]
    fn a_tap_goes_hands_free_until_the_next_press() {
        let mut s = Session::default();
        s.step(Input::Press, 0.0);
        assert_eq!(s.step(Input::Release, 0.1), None);
        assert_eq!(s.status(), Status::Recording { hands_free: true });
        assert_eq!(s.step(Input::Press, 5.0), Some(Effect::Transcribe { job: 1 }));
        assert_eq!(s.step(Input::Release, 6.0), None, "that press's release starts nothing");
    }

    #[test]
    fn cancel_drops_the_recording_and_any_late_text() {
        let mut s = Session::default();
        s.step(Input::Press, 0.0);
        assert_eq!(s.step(Input::Cancel, 1.0), Some(Effect::Discard));
        assert_eq!(s.step(Input::Release, 1.1), None);

        s.step(Input::Press, 2.0);
        s.step(Input::Release, 3.0);
        assert_eq!(s.step(Input::Cancel, 3.05), None);
        assert_eq!(s.step(heard(1, "late"), 3.1), None);
        assert_eq!(s.status(), Status::Idle);
    }

    #[test]
    fn speaking_again_while_the_last_take_transcribes_keeps_both() {
        let mut s = Session::default();
        s.step(Input::Press, 0.0);
        s.step(Input::Release, 1.0);
        assert_eq!(s.step(Input::Press, 1.05), Some(Effect::Start));
        assert_eq!(s.step(heard(1, "one"), 1.1), Some(Effect::Insert(said("one"))));
        assert_eq!(s.status(), Status::Recording { hands_free: false });
        assert_eq!(s.step(Input::Release, 2.0), Some(Effect::Transcribe { job: 2 }));
    }

    #[test]
    fn silence_and_a_lost_microphone_end_cleanly() {
        let mut s = Session::default();
        s.step(Input::Press, 0.0);
        s.step(Input::Release, 1.0);
        assert_eq!(s.step(Input::Heard { job: 1, said: None }, 1.1), Some(Effect::NothingHeard));
        s.step(Input::Press, 2.0);
        assert_eq!(s.step(Input::MicFailed, 2.1), Some(Effect::Discard));
        assert_eq!(s.step(Input::Release, 3.0), None);
        assert_eq!(s.status(), Status::Idle);
    }
}
