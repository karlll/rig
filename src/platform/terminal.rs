//! Reading the terminal (plans/m4.md, "Reading the terminal"): whole pastes as one task
//! (D43), and answers that nothing typed before the question can give (D42). Plain `std`;
//! what a target does differently is its [`Keyboard`].

use std::fs::File;
use std::io::{self, Read};
use std::mem::ManuallyDrop;
use std::os::fd::{FromRawFd, RawFd};
use std::time::{Duration, Instant};

use crate::interrupt::Interrupt;

/// A terminal in canonical mode: it hands over finished lines, and keeps the half-typed one.
pub trait Keyboard {
    /// One read: at most one line. Empty at the end of input; `Interrupted` after Ctrl-C.
    fn read(&mut self) -> io::Result<Vec<u8>>;
    /// Whether a finished line (or the end of input, or Ctrl-C: whatever lets `read`
    /// return) arrives within `wait`.
    fn ready(&mut self, wait: Duration) -> bool;
    /// The half-typed line, taken out of the terminal. Empty if there is none.
    fn take_partial(&mut self) -> io::Result<Vec<u8>>;
    /// Drops everything typed so far, the half-typed line too (D42).
    fn discard(&mut self) -> io::Result<()>;
}

/// What the user gave at the prompt.
#[derive(Debug, PartialEq, Eq)]
pub enum Input {
    /// One line or one paste, without its last line break.
    Task(String),
    /// Nothing but blanks.
    Empty,
    /// More than the cap; all of it is gone.
    TooLong,
    /// Ctrl-C.
    Interrupted,
    /// Ctrl-D, or the terminal is gone.
    End,
}

/// What the user said to a y/N question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    /// A line that is not a yes.
    No,
    /// The end of input, with no line typed: a no as well.
    End,
    /// Ctrl-C.
    Interrupted,
}

/// Lines that arrive within this time of each other are one paste (D43).
const PASTE_GAP: Duration = Duration::from_millis(50);
/// How long the rest of a paste that is too long is followed and dropped.
const DROP_TIME: Duration = Duration::from_secs(5);
/// The longest answer to a y/N question, in bytes; a longer one is a no.
const MAX_ANSWER: usize = 1024;
/// One read. Longer than any line a terminal finishes (1 024 bytes on macOS, 4 096 in waos).
const READ_SIZE: usize = 8192;
/// The most [`drain`] takes: well over what a terminal holds.
const MAX_DRAIN: usize = 64 * 1024;

/// Reads one task of at most `max` bytes: a line, or the lines of a paste. When a paste ends
/// in an unfinished line, that line is taken too and the task goes on to the next Enter.
pub fn read_task(k: &mut impl Keyboard, max: usize) -> io::Result<Input> {
    match task(k, max) {
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(Input::Interrupted),
        other => other,
    }
}

fn task(k: &mut impl Keyboard, max: usize) -> io::Result<Input> {
    let mut text = Vec::new();
    // Ends at Enter once nothing follows it, at the end of input, or past `max`.
    loop {
        let more = if !text.ends_with(b"\n") || k.ready(PASTE_GAP) {
            k.read()?
        } else {
            k.take_partial()?
        };
        if more.is_empty() {
            if text.is_empty() {
                return Ok(Input::End);
            }
            break;
        }
        text.extend_from_slice(&more);
        if text.len() > max {
            drop_paste(k, DROP_TIME)?;
            return Ok(Input::TooLong);
        }
    }
    let text = String::from_utf8_lossy(&text);
    let text = text.trim_end();
    Ok(if text.is_empty() {
        Input::Empty
    } else {
        Input::Task(text.to_owned())
    })
}

/// Drops what is typed and what still arrives of the same paste, for at most `time`.
fn drop_paste(k: &mut impl Keyboard, time: Duration) -> io::Result<()> {
    let start = Instant::now();
    loop {
        k.discard()?;
        if !k.ready(PASTE_GAP) || start.elapsed() >= time {
            // The unfinished last line, which `ready` does not see.
            return k.discard();
        }
    }
}

/// Discards what was typed before, calls `ask` (which prints the question), then reads one
/// line. An error means that nobody answered, which is never a yes; when the discarding
/// fails, the question is not even asked.
pub fn read_answer(k: &mut impl Keyboard, ask: impl FnOnce()) -> io::Result<Answer> {
    match answer(k, ask) {
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(Answer::Interrupted),
        other => other,
    }
}

fn answer(k: &mut impl Keyboard, ask: impl FnOnce()) -> io::Result<Answer> {
    k.discard()?;
    ask();
    let mut text = Vec::new();
    // One read is one line, unless Ctrl-D handed over an unfinished one.
    while !text.ends_with(b"\n") {
        let line = k.read()?;
        if line.is_empty() {
            if text.is_empty() {
                return Ok(Answer::End);
            }
            break;
        }
        text.extend_from_slice(&line);
        if text.len() > MAX_ANSWER {
            return Ok(Answer::No);
        }
    }
    Ok(if is_yes(&String::from_utf8_lossy(&text)) {
        Answer::Yes
    } else {
        Answer::No
    })
}

/// `y` or `yes`, in any case, with surrounding blanks.
fn is_yes(line: &str) -> bool {
    matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// [`Keyboard::read`] on `fd`. Not through `io::stdin()`, whose buffer [`Keyboard::ready`]
/// could not see.
pub(super) fn read_line(fd: RawFd, stop: &Interrupt) -> io::Result<Vec<u8>> {
    loop {
        // Ctrl-C may have come just before the read, which would then not notice it.
        if stop.is_raised() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        match read_once(fd) {
            // Some other signal: read on.
            Err(e) if e.kind() == io::ErrorKind::Interrupted && !stop.is_raised() => {}
            other => return other,
        }
    }
}

fn read_once(fd: RawFd) -> io::Result<Vec<u8>> {
    // SAFETY: the caller's fd stays open, and `ManuallyDrop` keeps this from closing it.
    let mut file = ManuallyDrop::new(unsafe { File::from_raw_fd(fd) });
    let mut buf = vec![0; READ_SIZE];
    let n = file.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

/// Everything waiting on `fd`, which must be set so that a read never waits (canonical mode
/// off, `VMIN` and `VTIME` 0), and whether that was all: at most about [`MAX_DRAIN`] is taken.
pub(super) fn drain(fd: RawFd) -> io::Result<(Vec<u8>, bool)> {
    let mut all = Vec::new();
    while all.len() < MAX_DRAIN {
        let bytes = read_once(fd)?;
        if bytes.is_empty() {
            return Ok((all, true));
        }
        all.extend_from_slice(&bytes);
    }
    Ok((all, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A scripted keyboard. `lines` are the finished lines that are there at once, `partial`
    /// the half-typed one behind them, and `later` what comes after a wait.
    #[derive(Default)]
    struct Fake {
        lines: VecDeque<&'static str>,
        partial: &'static str,
        later: VecDeque<&'static str>,
        interrupt_at_end: bool,
        discard_fails: bool,
        discards: usize,
    }

    impl Keyboard for Fake {
        fn read(&mut self) -> io::Result<Vec<u8>> {
            match self.lines.pop_front().or_else(|| self.later.pop_front()) {
                Some(line) => Ok(line.into()),
                None if self.interrupt_at_end => Err(io::ErrorKind::Interrupted.into()),
                None => Ok(Vec::new()),
            }
        }
        fn ready(&mut self, _: Duration) -> bool {
            !self.lines.is_empty()
        }
        fn take_partial(&mut self) -> io::Result<Vec<u8>> {
            Ok(std::mem::take(&mut self.partial).into())
        }
        fn discard(&mut self) -> io::Result<()> {
            if self.discard_fails {
                return Err(io::Error::other("no"));
            }
            self.discards += 1;
            self.lines.clear();
            self.partial = "";
            Ok(())
        }
    }

    fn lines(lines: &[&'static str]) -> Fake {
        Fake {
            lines: lines.iter().copied().collect(),
            ..Fake::default()
        }
    }

    fn task(text: &str) -> Input {
        Input::Task(text.into())
    }

    #[test]
    fn one_line_is_a_task_and_the_next_stays() {
        let mut k = lines(&["  list the files \n"]);
        k.later.push_back("and then\n");
        assert_eq!(read_task(&mut k, 100).unwrap(), task("  list the files"));
        assert_eq!(read_task(&mut k, 100).unwrap(), task("and then"));
        assert_eq!(read_task(&mut k, 100).unwrap(), Input::End);
    }

    #[test]
    fn a_paste_is_one_task() {
        let mut k = lines(&["one\n", "\n", "three\n"]);
        assert_eq!(read_task(&mut k, 100).unwrap(), task("one\n\nthree"));
    }

    #[test]
    fn a_paste_without_a_last_line_break_goes_on_to_enter() {
        let mut k = lines(&["one\n", "two\n"]);
        k.partial = "thr";
        k.later.push_back("ee\n");
        k.later.push_back("the next task\n");
        assert_eq!(read_task(&mut k, 100).unwrap(), task("one\ntwo\nthree"));
        assert_eq!(read_task(&mut k, 100).unwrap(), task("the next task"));
    }

    #[test]
    fn blank_lines_are_empty() {
        assert_eq!(read_task(&mut lines(&["\n"]), 100).unwrap(), Input::Empty);
        let mut k = lines(&["  \n", "\n"]);
        assert_eq!(read_task(&mut k, 100).unwrap(), Input::Empty);
    }

    #[test]
    fn the_cap_holds_and_the_rest_is_dropped() {
        assert_eq!(read_task(&mut lines(&["1234\n"]), 5).unwrap(), task("1234"));

        let mut k = lines(&["1234\n", "5\n", "6\n"]);
        k.partial = "7";
        assert_eq!(read_task(&mut k, 5).unwrap(), Input::TooLong);
        assert!(k.lines.is_empty() && k.partial.is_empty());

        // The unfinished line counts too.
        let mut k = lines(&["1234\n"]);
        k.partial = "5";
        assert_eq!(read_task(&mut k, 5).unwrap(), Input::TooLong);
    }

    #[test]
    fn the_rest_of_an_endless_paste_is_not_followed_for_ever() {
        struct Endless;
        impl Keyboard for Endless {
            fn read(&mut self) -> io::Result<Vec<u8>> {
                Ok(b"y\n".to_vec())
            }
            fn ready(&mut self, _: Duration) -> bool {
                true
            }
            fn take_partial(&mut self) -> io::Result<Vec<u8>> {
                Ok(Vec::new())
            }
            fn discard(&mut self) -> io::Result<()> {
                std::thread::sleep(Duration::from_millis(10));
                Ok(())
            }
        }
        let start = Instant::now();
        drop_paste(&mut Endless, Duration::from_millis(50)).unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn the_end_of_input() {
        assert_eq!(read_task(&mut lines(&[]), 100).unwrap(), Input::End);
        // Ctrl-D in the middle of a line only hands the line over; a second one ends it.
        assert_eq!(read_task(&mut lines(&["ab"]), 100).unwrap(), task("ab"));
        assert_eq!(
            read_task(&mut lines(&["ab", "c\n"]), 9).unwrap(),
            task("abc")
        );
    }

    #[test]
    fn an_interrupt_drops_the_task() {
        let mut k = lines(&[]);
        k.interrupt_at_end = true;
        assert_eq!(read_task(&mut k, 100).unwrap(), Input::Interrupted);

        // Between a paste and its Enter.
        let mut k = lines(&["one\n"]);
        k.partial = "two";
        k.interrupt_at_end = true;
        assert_eq!(read_task(&mut k, 100).unwrap(), Input::Interrupted);
    }

    /// A keyboard where `typed` comes after the question.
    fn answering(typed: &'static str) -> Fake {
        Fake {
            later: [typed].into(),
            ..Fake::default()
        }
    }

    #[test]
    fn only_y_and_yes_are_a_yes() {
        for yes in ["y\n", "Y\n", "yes\n", " YES \n"] {
            let a = read_answer(&mut answering(yes), || ()).unwrap();
            assert_eq!(a, Answer::Yes, "{yes:?}");
        }
        for no in ["\n", "n\n", "yy\n", "yes please\n", "ja\n"] {
            let a = read_answer(&mut answering(no), || ()).unwrap();
            assert_eq!(a, Answer::No, "{no:?}");
        }
        // The end of input, and an answer that is too long.
        assert_eq!(read_answer(&mut lines(&[]), || ()).unwrap(), Answer::End);
        let long: &'static str = format!("{}y\n", " ".repeat(MAX_ANSWER)).leak();
        assert_eq!(
            read_answer(&mut answering(long), || ()).unwrap(),
            Answer::No
        );
    }

    #[test]
    fn earlier_input_does_not_answer() {
        let mut k = answering("\n");
        k.lines.push_back("y\n");
        k.partial = "y";
        let mut asked = false;
        let a = read_answer(&mut k, || asked = true).unwrap();
        assert_eq!((a, asked, k.discards), (Answer::No, true, 1));
    }

    #[test]
    fn an_interrupt_is_not_an_answer() {
        let mut k = lines(&[]);
        k.interrupt_at_end = true;
        assert_eq!(read_answer(&mut k, || ()).unwrap(), Answer::Interrupted);
    }

    #[test]
    fn without_a_discard_nothing_is_asked() {
        let mut k = answering("y\n");
        k.discard_fails = true;
        let r = read_answer(&mut k, || panic!("asked"));
        assert_eq!(r.unwrap_err().to_string(), "no");
    }
}
