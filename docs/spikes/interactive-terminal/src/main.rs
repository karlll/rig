//! Spike: what rig's interactive mode needs from the terminal (../interactive-terminal.md).
//! Five parts, each ended by the person at the keyboard.

use std::fs::File;
use std::io::{self, Read, Write};
use std::mem::ManuallyDrop;
use std::os::fd::FromRawFd;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

static INTERRUPTS: AtomicU32 = AtomicU32::new(0);
const SLICE: Duration = Duration::from_millis(50);

#[cfg(not(target_os = "wasi"))]
mod os {
    use super::*;
    use std::os::unix::process::CommandExt;
    pub use std::process::{Command, Stdio};

    extern "C" fn on_int(_: libc::c_int) {
        INTERRUPTS.fetch_add(1, Ordering::SeqCst);
    }
    pub fn catch() {
        unsafe {
            let mut a: libc::sigaction = std::mem::zeroed();
            a.sa_sigaction = on_int as *const () as usize;
            // No SA_RESTART: a blocked read must return.
            assert_eq!(libc::sigaction(libc::SIGINT, &a, std::ptr::null_mut()), 0);
        }
    }
    pub fn block() {
        unsafe {
            let mut s: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut s);
            libc::sigaddset(&mut s, libc::SIGINT);
            libc::pthread_sigmask(libc::SIG_BLOCK, &s, std::ptr::null_mut());
        }
    }
    pub fn pause(d: Duration) {
        thread::sleep(d);
    }
    pub fn readable(wait: Duration) -> bool {
        let mut p = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
        unsafe { libc::poll(&mut p, 1, wait.as_millis() as i32) > 0 }
    }
    /// Everything typed so far is gone, the half-typed line too.
    pub fn discard_input() {
        unsafe { libc::tcflush(0, libc::TCIFLUSH) };
    }
    pub fn sleeper() -> (u32, Box<dyn Read + Send>) {
        let mut c = Command::new("/bin/sh").args(["-c", "sleep 20"]).process_group(0)
            .stdin(Stdio::null()).stdout(Stdio::piped()).spawn().unwrap();
        (c.id(), Box::new(c.stdout.take().unwrap()))
    }
    pub fn alive(pgid: u32) -> bool {
        unsafe { libc::kill(-(pgid as i32), 0) == 0 }
    }
    pub fn kill(pgid: u32) {
        unsafe { libc::kill(-(pgid as i32), libc::SIGKILL) };
    }
}

#[cfg(target_os = "wasi")]
mod os {
    use super::*;
    use waos::poll::{Interest, PollFd, poll};
    use waos::signal::{self, SigSet, Signal};
    use waos::{Command, Stdio};

    fn on_int(_: Signal) {
        INTERRUPTS.fetch_add(1, Ordering::SeqCst);
    }
    pub fn catch() {
        waos::link_startup();
        signal::set_handler(Signal::INT, on_int).unwrap();
    }
    pub fn block() {
        signal::block(SigSet::of(&[Signal::INT])).unwrap();
    }
    /// Not `thread::sleep`: wasi-libc reports an interrupted sleep as ENOTSUP, and std
    /// panics on it. A signal ends this one early.
    pub fn pause(d: Duration) {
        let _ = poll(&mut [], Some(d));
    }
    pub fn readable(wait: Duration) -> bool {
        poll(&mut [PollFd::new(0, Interest::Read)], Some(wait)).is_ok_and(|n| n > 0)
    }
    /// Everything typed so far is gone, the half-typed line too. waos has no tcflush:
    /// leaving canonical mode releases the half-typed line as readable bytes.
    pub fn discard_input() {
        const ICANON: u32 = 0x2;
        let Ok(old) = waos::tty::attributes(0) else { return };
        let mut raw = old;
        raw.lflag &= !ICANON;
        if waos::tty::set_attributes(0, &raw).is_err() {
            return;
        }
        while readable(Duration::ZERO) {
            if !matches!(read_once(), Ok(s) if !s.is_empty()) {
                break;
            }
        }
        let _ = waos::tty::set_attributes(0, &old);
    }
    pub fn sleeper() -> (u32, Box<dyn Read + Send>) {
        let mut c = Command::new("/bin/hush").arg("-c").arg("sleep 20").process_group(0)
            .stdin(Stdio::null()).stdout(Stdio::piped()).spawn().unwrap();
        (c.pid, Box::new(c.stdout.take().unwrap()))
    }
    pub fn alive(pgid: u32) -> bool {
        signal::kill_group(pgid, Signal(0)).is_ok()
    }
    pub fn kill(pgid: u32) {
        let _ = signal::kill_group(pgid, Signal::KILL);
    }
}

/// One read of the terminal: at most one line. Not through `io::stdin()`, whose buffer
/// `poll` cannot see.
fn read_once() -> io::Result<String> {
    let mut f = ManuallyDrop::new(unsafe { File::from_raw_fd(0) });
    let mut buf = [0u8; 8192];
    let n = f.read(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf[..n]).into_owned())
}

fn say(s: &str) {
    eprint!("{s}");
    let _ = io::stderr().flush();
}

/// Waits for a blocked worker in slices, as a model call would be waited for.
fn wait_for_worker(mask: bool) {
    let before = INTERRUPTS.load(Ordering::SeqCst);
    let (pgid, mut out) = os::sleeper();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        if mask {
            os::block();
        }
        let mut b = [0u8; 64];
        let _ = tx.send(out.read(&mut b));
    });
    let start = Instant::now();
    let mut worker = None;
    let mut noticed = None;
    while start.elapsed() < Duration::from_secs(20) {
        if worker.is_none() {
            worker = rx.try_recv().ok();
        }
        if INTERRUPTS.load(Ordering::SeqCst) > before {
            noticed = Some(start.elapsed());
            break;
        }
        os::pause(SLICE);
    }
    os::pause(SLICE * 2);
    worker = worker.or(rx.try_recv().ok());
    eprintln!(
        "  noticed: {noticed:?}; the worker's read: {}; the child is alive: {}",
        match &worker {
            None => "still blocked".to_owned(),
            Some(r) => format!("{r:?}"),
        },
        os::alive(pgid)
    );
    os::kill(pgid);
    os::pause(SLICE * 4);
    eprintln!("  after the kill, the child's group is alive: {}", os::alive(pgid));
}

fn main() {
    os::catch();

    eprintln!("1. The prompt. Type lines, paste lines, press Ctrl-C; Ctrl-D ends this part.");
    loop {
        say("spike> ");
        match read_once() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => eprintln!("\n  interrupted at the prompt"),
            Err(e) => {
                eprintln!("  error: {e:?}");
                break;
            }
            Ok(s) if s.is_empty() => {
                eprintln!("\n  end of input");
                break;
            }
            Ok(mut s) => {
                while os::readable(SLICE) {
                    match read_once() {
                        Ok(more) if !more.is_empty() => s.push_str(&more),
                        _ => break,
                    }
                }
                eprintln!("  one task: {} lines, {} bytes: {:?}", s.lines().count(), s.len(),
                    s.chars().take(60).collect::<String>());
            }
        }
    }

    eprintln!("2. A blocked worker, SIGINT not masked in it. Press Ctrl-C once.");
    wait_for_worker(false);
    eprintln!("3. The same, SIGINT masked in the worker. Press Ctrl-C once.");
    wait_for_worker(true);

    for (part, all) in [("4a", false), ("4b", true)] {
        eprintln!("{part}. Typed ahead. Within 5 s type `y` and Enter, then `y` without Enter.");
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            os::pause(SLICE);
        }
        if all {
            os::discard_input();
            eprintln!("\n  discarded all input");
        } else {
            let mut dropped = String::new();
            while os::readable(Duration::ZERO) {
                match read_once() {
                    Ok(s) if !s.is_empty() => dropped.push_str(&s),
                    _ => break,
                }
            }
            eprintln!("\n  read and dropped the finished lines: {dropped:?}");
        }
        say("  run it? [y/N] (press only Enter) ");
        eprintln!("  the answer: {:?}", read_once());
    }

    eprintln!("5. Done; the shell's prompt should work as before.");
}
