//! Reads the first gamepad from /dev/input (evdev), including one plugged in later.

use std::fs::File;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Connected(String),
    Disconnected,
    /// Linux BTN_* code. Triggers and the d-pad are reported as buttons too.
    Button(u32, bool),
    /// 0-1 left stick, 2-3 right stick, 4-5 triggers (0..1), 6-7 d-pad.
    Axis(usize, f32),
}

const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
/// Linux ABS_* code for each of our axes.
const ABS: [u16; 8] = [0, 1, 3, 4, 2, 5, 16, 17];
const RESCAN: Duration = Duration::from_secs(2);

struct Device { file: File, range: [(f32, f32); 8], value: [f32; 8], sony: bool }

#[derive(Default)]
pub struct Gamepad { device: Option<Device>, scanned: Option<Instant> }

fn ioctl_read(fd: i32, nr: u64, buf: &mut [u8]) -> bool {
    let request = 2u64 << 30 | (buf.len() as u64) << 16 | 0x45 << 8 | nr;
    // SAFETY: EVIOCG* writes at most the length encoded in the request, which is the buffer's.
    unsafe { libc::ioctl(fd, request as _, buf.as_mut_ptr()) >= 0 }
}

fn open(path: &std::path::Path) -> Option<(Device, String)> {
    let file = File::options().read(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(path).ok()?;
    let fd = file.as_raw_fd();
    let mut bits = [0u8; 96];
    if !ioctl_read(fd, 0x20 + EV_KEY as u64, &mut bits) || bits[0x130 / 8] >> (0x130 % 8) & 1 == 0 { return None; }
    let mut name = [0u8; 80];
    ioctl_read(fd, 0x06, &mut name);
    let name = String::from_utf8_lossy(name.split(|b| *b == 0).next().unwrap_or(&[])).trim().to_string();
    let mut id = [0u8; 8]; // bustype, vendor, product, version
    ioctl_read(fd, 0x02, &mut id);
    let mut range = [(0.0, 0.0); 8];
    for (n, code) in ABS.iter().enumerate() {
        let mut info = [0u8; 24]; // value, minimum, maximum, fuzz, flat, resolution
        if ioctl_read(fd, 0x40 + *code as u64, &mut info) {
            let int = |i: usize| i32::from_ne_bytes(info[i * 4..i * 4 + 4].try_into().unwrap()) as f32;
            range[n] = (int(1), int(2));
        }
    }
    // Without two sticks it is a remote, a wheel or a virtual device.
    if range[..2].iter().any(|r| r.1 <= r.0) { return None; }
    let sony = u16::from_ne_bytes([id[2], id[3]]) == 0x054c;
    Some((Device { file, range, value: [0.0; 8], sony }, if name.is_empty() { "Controller".into() } else { name }))
}

impl Device {
    fn axis(&mut self, code: u16, raw: i32, out: &mut Vec<Event>) {
        let Some(n) = ABS.iter().position(|a| *a == code) else { return };
        let (min, max) = self.range[n];
        if max <= min { return; }
        let unit = ((raw as f32 - min) / (max - min)).clamp(0.0, 1.0);
        let trigger = n == 4 || n == 5;
        let mut v = if trigger { unit } else { unit * 2.0 - 1.0 };
        if n < 4 && v.abs() < 0.01 { v = 0.0; }
        let old = std::mem::replace(&mut self.value[n], v);
        if old == v { return; }
        out.push(Event::Axis(n, v));
        if trigger {
            let code = if n == 4 { 0x138 } else { 0x139 };
            if (old > 0.5) != (v > 0.5) { out.push(Event::Button(code, v > 0.5)); }
        } else if n >= 6 {
            let (minus, plus) = if n == 6 { (0x222, 0x223) } else { (0x220, 0x221) };
            if (old < -0.5) != (v < -0.5) { out.push(Event::Button(minus, v < -0.5)); }
            if (old > 0.5) != (v > 0.5) { out.push(Event::Button(plus, v > 0.5)); }
        }
    }
}

impl Gamepad {
    pub fn fd(&self) -> i32 { self.device.as_ref().map_or(-1, |d| d.file.as_raw_fd()) }

    /// Events since the last call; never blocks.
    pub fn read(&mut self) -> Vec<Event> {
        let mut out = vec![];
        if self.device.is_none() {
            if self.scanned.is_some_and(|t| t.elapsed() < RESCAN) { return out; }
            self.scanned = Some(Instant::now());
            let mut paths: Vec<_> = std::fs::read_dir("/dev/input").into_iter().flatten().flatten().map(|e| e.path())
                .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("event"))).collect();
            paths.sort();
            let Some((device, name)) = paths.iter().find_map(|p| open(p)) else { return out };
            self.device = Some(device);
            out.push(Event::Connected(name));
        }
        let Some(d) = &mut self.device else { return out };
        let mut buf = [0u8; 24 * 64]; // struct input_event: 16 bytes of time, type, code, value
        loop {
            match d.file.read(&mut buf) {
                Ok(n) if n >= 24 => for e in buf[..n].chunks_exact(24) {
                    let kind = u16::from_ne_bytes([e[16], e[17]]);
                    let code = u16::from_ne_bytes([e[18], e[19]]);
                    let value = i32::from_ne_bytes(e[20..24].try_into().unwrap());
                    if kind == EV_ABS { d.axis(code, value, &mut out); }
                    // Triggers are taken from their axes, which every pad with BTN_TL2 has as well.
                    if kind == EV_KEY && value < 2 && (0x130..=0x13e).contains(&code) && code != 0x138 && code != 0x139 {
                        // Sony pads call square "west"; the kernel's X/Y names follow Microsoft's layout.
                        let code = match code { 0x133 if d.sony => 0x134, 0x134 if d.sony => 0x133, c => c };
                        out.push(Event::Button(code as u32, value == 1));
                    }
                },
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                _ => { // unplugged
                    self.device = None;
                    self.scanned = Some(Instant::now());
                    out.push(Event::Disconnected);
                    break;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_become_buttons_too() {
        let mut d = Device { file: File::open("/dev/null").unwrap(), range: [(-32768.0, 32767.0); 8], value: [0.0; 8], sony: false };
        d.range[4] = (0.0, 255.0);
        d.range[6] = (-1.0, 1.0);
        let mut out = vec![];
        d.axis(2, 255, &mut out);
        d.axis(16, -1, &mut out);
        d.axis(16, 1, &mut out);
        d.axis(0, 0, &mut out); // centre noise
        assert_eq!(out, [Event::Axis(4, 1.0), Event::Button(0x138, true), Event::Axis(6, -1.0), Event::Button(0x222, true),
            Event::Axis(6, 1.0), Event::Button(0x222, false), Event::Button(0x223, true)]);
    }
}
