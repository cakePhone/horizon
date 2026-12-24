//! Vibration through a Linux event device that takes `FF_RUMBLE` and nothing else
//! (docs/controllers.md "Rumble"). Gilrs only vibrates pads that also list the periodic effects
//! and a gain, which the kernel adds for every real pad's driver. A pad made in user space lists
//! what its maker asked for: Steam Input's virtual pad (28de:11ff) says `FF_RUMBLE` alone.
//!
//! The end of a vibration is written too. A user-space pad has to keep the effect's own length
//! itself, and Steam's doesn't: it goes on until it is told to stop
//! (<https://github.com/ValveSoftware/steam-for-linux/issues/13997>).
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const EV_FF: u16 = 0x15;
const FF_RUMBLE: u16 = 0x50;
/// Room for `FF_MAX` (0x7f).
type FfBits = [u8; 16];
const EVIOCGBIT_FF: libc::Ioctl = libc::_IOR::<FfBits>(b'E' as u32, 0x20 + EV_FF as u32);
const EVIOCGID: libc::Ioctl = libc::_IOR::<libc::input_id>(b'E' as u32, 0x02);
/// As long as gilrs reads it, so the two compare.
type Name = [u8; 128];
const EVIOCGNAME: libc::Ioctl = libc::_IOR::<Name>(b'E' as u32, 0x06);
const EVIOCSFF: libc::Ioctl = libc::_IOW::<libc::ff_effect>(b'E' as u32, 0x80);

/// One vibration: the two motors' levels and how long they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pulse {
    pub strong: u16,
    pub weak: u16,
    pub length: Duration,
}

/// How long letting go of a pad waits for its last stop to be written.
const LAST_STOP: Duration = Duration::from_millis(100);

/// An open event device and the thread that writes to it: uploading an effect to a user-space
/// pad waits for its maker's answer. Dropped, the vibration stops.
pub struct Link {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    slot: Mutex<Slot>,
    changed: Condvar,
}

/// What the thread should do next. It holds one vibration, the newest, so none pile up behind a
/// pad that is slow to answer.
#[derive(Default)]
struct Slot {
    pulse: Option<Pulse>,
    /// Stop first, before `pulse`.
    stop: bool,
    /// The thread has started a vibration and not stopped it.
    playing: bool,
    closed: bool,
    /// The thread is done: let go of, or the pad went away.
    ended: bool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Link {
    /// Open the event device at `path`; an error when it can't be written to, takes no
    /// `FF_RUMBLE`, or isn't the pad with these ids and this name: a path goes to another device
    /// once its own is unplugged.
    pub fn open(path: &Path, ids: Option<(u16, u16)>, name: &str) -> io::Result<Link> {
        let file = OpenOptions::new().write(true).open(path)?;
        let (vendor, product, found) = identity(&file)?;
        if ids != Some((vendor, product)) || name != found {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("it is another device now, {found} ({vendor:04x}:{product:04x})"),
            ));
        }
        if !takes_rumble(&ff_bits(&file)?) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "it lists no FF_RUMBLE",
            ));
        }
        Link::start(Device { file, effect: -1 })
    }

    fn start(mut motors: impl Motors + Send + 'static) -> io::Result<Link> {
        let shared = Arc::new(Shared::default());
        let link = Link {
            shared: shared.clone(),
        };
        std::thread::Builder::new()
            .name("pad rumble".into())
            .spawn(move || {
                run(&mut motors, &shared);
                shared.lock().ended = true;
                shared.changed.notify_all();
            })?;
        Ok(link)
    }

    /// Play a vibration in place of the one playing.
    pub fn play(&self, pulse: Pulse) {
        self.shared.lock().pulse = Some(pulse);
        self.shared.changed.notify_all();
    }

    /// Stop at once.
    pub fn stop(&self) {
        let mut slot = self.shared.lock();
        slot.pulse = None;
        slot.stop |= slot.playing;
        self.shared.changed.notify_all();
    }

    /// Whether the pad went away: nothing more is written.
    pub fn ended(&self) -> bool {
        self.shared.lock().ended
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let mut slot = self.shared.lock();
        slot.closed = true;
        self.shared.changed.notify_all();
        // A pad that doesn't answer in time is left to the thread, or to the kernel, which
        // removes the effect as the game's exit closes the file.
        let _ = self
            .shared
            .changed
            .wait_timeout_while(slot, LAST_STOP, |slot| !slot.ended);
    }
}

/// The device's vendor, product and name.
fn identity(file: &File) -> io::Result<(u16, u16, String)> {
    // SAFETY: `input_id` is plain integers, for which zero is a value.
    let mut id: libc::input_id = unsafe { std::mem::zeroed() };
    let mut name: Name = [0; 128];
    // SAFETY: each request carries its buffer's size, so the kernel writes at most that much.
    let failed = unsafe {
        libc::ioctl(file.as_raw_fd(), EVIOCGID, &raw mut id) < 0
            || libc::ioctl(file.as_raw_fd(), EVIOCGNAME, name.as_mut_ptr()) < 0
    };
    if failed {
        return Err(io::Error::last_os_error());
    }
    let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
    let name = String::from_utf8_lossy(&name[..end]).into_owned();
    Ok((id.vendor, id.product, name))
}

fn takes_rumble(bits: &FfBits) -> bool {
    bits[usize::from(FF_RUMBLE / 8)] & (1 << (FF_RUMBLE % 8)) != 0
}

fn ff_bits(file: &File) -> io::Result<FfBits> {
    let mut bits = FfBits::default();
    // SAFETY: the request carries the buffer's size, so the kernel writes at most that much.
    let result = unsafe { libc::ioctl(file.as_raw_fd(), EVIOCGBIT_FF, bits.as_mut_ptr()) };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(bits)
}

/// Which step failed, for the log, and why.
type Written = Result<(), (&'static str, io::Error)>;

/// What the thread drives: the event device, or a test's record of it.
trait Motors {
    fn play(&mut self, pulse: Pulse) -> Written;
    fn stop(&mut self) -> Written;
}

/// Play what arrives until the link is let go of or the pad is gone. Each step's
/// first failure is logged.
fn run(motors: &mut impl Motors, shared: &Shared) {
    let mut failed = Vec::new();
    let mut end = None;
    while let Some(next) = next(shared, end) {
        let result = match next {
            Some(pulse) => {
                let result = motors.play(pulse);
                end = Some(Instant::now() + pulse.length);
                result
            }
            None => {
                end = None;
                motors.stop()
            }
        };
        if let Err((step, e)) = result {
            if !failed.contains(&step) {
                failed.push(step);
                log::warn!("Controller vibration: the event device refused to {step}: {e}");
            }
            if e.raw_os_error() == Some(libc::ENODEV) {
                return;
            }
        }
    }
}

/// Wait for the next thing to write: a vibration, or `Some(None)` to stop the one that plays
/// until `end`. `None` when the link was let go of and nothing plays.
fn next(shared: &Shared, end: Option<Instant>) -> Option<Option<Pulse>> {
    let mut slot = shared.lock();
    loop {
        let left = end.map(|end| end.saturating_duration_since(Instant::now()));
        if slot.playing && (slot.stop || slot.closed || left == Some(Duration::ZERO)) {
            slot.playing = false;
            slot.stop = false;
            return Some(None);
        }
        if slot.closed {
            return None;
        }
        if let Some(pulse) = slot.pulse.take() {
            slot.playing = true;
            return Some(Some(pulse));
        }
        slot = match left {
            Some(left) => {
                let waited = shared.changed.wait_timeout(slot, left);
                waited.unwrap_or_else(PoisonError::into_inner).0
            }
            None => {
                let waited = shared.changed.wait(slot);
                waited.unwrap_or_else(PoisonError::into_inner)
            }
        };
    }
}

struct Device {
    file: File,
    /// The uploaded effect, -1 before the first. One is enough: each vibration rewrites it.
    /// Closing the file removes it.
    effect: i16,
}

impl Device {
    fn upload(&mut self, pulse: Pulse) -> io::Result<()> {
        // SAFETY: `ff_effect` is plain integers, for which zero is a value.
        let mut effect: libc::ff_effect = unsafe { std::mem::zeroed() };
        effect.type_ = FF_RUMBLE;
        effect.id = self.effect;
        effect.replay.length = u16::try_from(pulse.length.as_millis()).unwrap_or(u16::MAX);
        let levels = libc::ff_rumble_effect {
            strong_magnitude: pulse.strong,
            weak_magnitude: pulse.weak,
        };
        // SAFETY: `u` stands for the C union, whose size and alignment cover `ff_rumble_effect`;
        // the ioctl reads and writes one `ff_effect`.
        let result = unsafe {
            (&raw mut effect.u)
                .cast::<libc::ff_rumble_effect>()
                .write(levels);
            libc::ioctl(self.file.as_raw_fd(), EVIOCSFF, &raw mut effect)
        };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        self.effect = effect.id;
        Ok(())
    }

    fn run_effect(&mut self, times: i32) -> io::Result<()> {
        // SAFETY: `input_event` is plain integers, for which zero is a value.
        let mut event: libc::input_event = unsafe { std::mem::zeroed() };
        event.type_ = EV_FF;
        event.code = self.effect as u16;
        event.value = times;
        // SAFETY: the bytes of `event`, zeroed whole above, for as long as it lives.
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&raw const event).cast::<u8>(),
                size_of::<libc::input_event>(),
            )
        };
        self.file.write_all(bytes)
    }
}

impl Motors for Device {
    fn play(&mut self, pulse: Pulse) -> Written {
        if let Err(e) = self.upload(pulse) {
            // The kernel no longer knows the effect: upload it as a new one, as SDL does.
            if self.effect < 0 || e.raw_os_error() != Some(libc::EINVAL) {
                return Err(("take the effect", e));
            }
            self.effect = -1;
            self.upload(pulse).map_err(|e| ("take the effect", e))?;
        }
        self.run_effect(1).map_err(|e| ("play it", e))
    }

    fn stop(&mut self) -> Written {
        if self.effect < 0 {
            return Ok(());
        }
        self.run_effect(0).map_err(|e| ("stop it", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{self, Receiver, Sender};

    /// A pad that reports each write, `None` for a stop, and answers it once `answers` has a
    /// word for it.
    struct Pad {
        written: Sender<Option<u16>>,
        answers: Option<Receiver<()>>,
    }

    impl Pad {
        fn write(&self, what: Option<u16>) -> Written {
            let _ = self.written.send(what);
            if let Some(answers) = &self.answers {
                let _ = answers.recv();
            }
            Ok(())
        }
    }

    impl Motors for Pad {
        fn play(&mut self, pulse: Pulse) -> Written {
            self.write(Some(pulse.strong))
        }
        fn stop(&mut self) -> Written {
            self.write(None)
        }
    }

    fn pad(answers: Option<Receiver<()>>) -> (Link, Receiver<Option<u16>>) {
        let (written, writes) = mpsc::channel();
        (Link::start(Pad { written, answers }).unwrap(), writes)
    }

    fn pulse(strong: u16, millis: u64) -> Pulse {
        Pulse {
            strong,
            weak: 0,
            length: Duration::from_millis(millis),
        }
    }

    fn next_write(writes: &Receiver<Option<u16>>) -> Option<u16> {
        writes.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    /// `B: FF=` in /proc/bus/input/devices, high word first.
    fn listed(high: u64, low: u64) -> FfBits {
        let mut bits = FfBits::default();
        bits[..8].copy_from_slice(&low.to_le_bytes());
        bits[8..].copy_from_slice(&high.to_le_bytes());
        bits
    }

    #[test]
    fn steams_virtual_pad_takes_rumble() {
        assert!(takes_rumble(&listed(0x10000, 0)), "Steam's: FF=10000 0");
        assert!(
            takes_rumble(&listed(0x1_0703_0000, 0)),
            "a real pad's driver: FF=107030000 0"
        );
        assert!(!takes_rumble(&listed(0, 0)));
        assert!(!takes_rumble(&listed(0x1_0702_0000, 0)), "no FF_RUMBLE");
    }

    #[test]
    fn a_vibration_is_told_to_stop_when_its_time_is_up() {
        let (link, writes) = pad(None);
        link.play(pulse(7, 20));
        assert_eq!(next_write(&writes), Some(7));
        assert_eq!(next_write(&writes), None);
    }

    #[test]
    fn a_stop_or_letting_go_ends_a_long_vibration_at_once() {
        let (link, writes) = pad(None);
        link.play(pulse(7, 60_000));
        assert_eq!(next_write(&writes), Some(7));
        link.stop();
        assert_eq!(next_write(&writes), None);
        link.play(pulse(8, 60_000));
        assert_eq!(next_write(&writes), Some(8));
        drop(link);
        assert_eq!(next_write(&writes), None);
    }

    #[test]
    fn a_pad_that_stalls_gets_the_stop_first_and_then_only_the_newest_vibration() {
        let (answer, answers) = mpsc::channel();
        let (link, writes) = pad(Some(answers));
        link.play(pulse(1, 60_000));
        assert_eq!(next_write(&writes), Some(1));
        link.play(pulse(2, 60_000));
        link.stop();
        link.play(pulse(3, 60_000));
        link.play(pulse(4, 60_000));
        for _ in 0..2 {
            answer.send(()).unwrap();
        }
        assert_eq!(next_write(&writes), None);
        assert_eq!(next_write(&writes), Some(4));
        // It never answers this one: letting go doesn't wait for it.
        let started = Instant::now();
        drop(link);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
