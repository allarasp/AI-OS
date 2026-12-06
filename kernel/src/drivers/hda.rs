//! Intel High Definition Audio: the controller (CORB/RIRB command rings,
//! one output stream) and a generic codec path finder. Sound is 48 kHz,
//! 16-bit stereo, streamed from a DMA ring that `poll()` keeps filled from
//! a sample queue on the UI core (no interrupts).
//!
//! Codec setup follows the HDA spec's widget graph: every output pin the
//! firmware marks as connected (speaker, headphone, line out) is routed
//! back through selectors and mixers to a DAC; amplifiers on the way are
//! unmuted, pins are enabled (headphone amp, EAPD for internal speakers).
//! When headphones are plugged in, the internal speaker is muted.

use crate::hw::pci::Device;
use crate::mm::regions::alloc_dma32;
use crate::sys::sync::IrqLock;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const GCAP: u64 = 0x00;
const GCTL: u64 = 0x08;
const STATESTS: u64 = 0x0e;
const CORBLBASE: u64 = 0x40;
const CORBUBASE: u64 = 0x44;
const CORBWP: u64 = 0x48;
const CORBRP: u64 = 0x4a;
const CORBCTL: u64 = 0x4c;
const CORBSIZE: u64 = 0x4e;
const RIRBLBASE: u64 = 0x50;
const RIRBUBASE: u64 = 0x54;
const RIRBWP: u64 = 0x58;
const RINTCNT: u64 = 0x5a;
const RIRBCTL: u64 = 0x5c;
const RIRBSTS: u64 = 0x5d;
const RIRBSIZE: u64 = 0x5e;

pub const RATE: u32 = 48_000;
/// stereo 16-bit frames in the DMA ring (0.5 s)
const RING_FRAMES: usize = 24_000;
const RING_BYTES: usize = RING_FRAMES * 4;
const BDL_ENTRIES: usize = 2;
/// stream tag of our output stream
const TAG: u32 = 1;

fn r8(a: u64) -> u8 {
    unsafe { core::ptr::read_volatile(a as *const u8) }
}
fn r16(a: u64) -> u16 {
    unsafe { core::ptr::read_volatile(a as *const u16) }
}
fn r32(a: u64) -> u32 {
    unsafe { core::ptr::read_volatile(a as *const u32) }
}
fn w8(a: u64, v: u8) {
    unsafe { core::ptr::write_volatile(a as *mut u8, v) }
}
fn w16(a: u64, v: u16) {
    unsafe { core::ptr::write_volatile(a as *mut u16, v) }
}
fn w32(a: u64, v: u32) {
    unsafe { core::ptr::write_volatile(a as *mut u32, v) }
}

fn wait(mut f: impl FnMut() -> bool, ms: u64) -> bool {
    let end = crate::time::uptime_ms() + ms;
    while crate::time::uptime_ms() < end {
        if f() {
            return true;
        }
        core::hint::spin_loop();
    }
    f()
}

#[derive(Clone, Debug)]
pub struct Output {
    pub pin: u8,
    /// "speaker", "headphones", "line out"
    pub kind: &'static str,
    pub path: Vec<u8>,
    pub dac: u8,
    pub jack: bool,
}

struct Hda {
    base: u64,
    pci: (u8, u8, u8),
    corb: *mut u32,
    rirb: *mut u64,
    corb_n: u16,
    rirb_n: u16,
    rirb_rp: u16,
    codec: u8,
    vendor: u32,
    afg: u8,
    outputs: Vec<Output>,
    /// output stream descriptor base
    sd: u64,
    ring: *mut i16,
    running: bool,
    /// next frame index in the ring to write
    wpos: usize,
    /// frames of silence written since the queue ran dry
    idle: usize,
    volume: u8,
    muted_speaker: bool,
    err: Option<String>,
}

unsafe impl Send for Hda {}

static HDA: IrqLock<Option<Hda>> = IrqLock::new(None);
/// stereo frames waiting to be played
static QUEUE: IrqLock<VecDeque<(i16, i16)>> = IrqLock::new(VecDeque::new());

impl Hda {
    fn cmd(&mut self, nid: u8, verb: u32, payload: u32) -> Option<u32> {
        let v = if verb >= 0x100 { (verb << 8) | (payload & 0xff) } else { (verb << 16) | (payload & 0xffff) };
        let c = (self.codec as u32) << 28 | (nid as u32) << 20 | v;
        let wp = (r16(self.base + CORBWP) & 0xff).wrapping_add(1) % self.corb_n;
        unsafe { core::ptr::write_volatile(self.corb.add(wp as usize), c) };
        w16(self.base + CORBWP, wp);
        let mut out = None;
        wait(
            || {
                let hw = r16(self.base + RIRBWP) & 0xff;
                while self.rirb_rp != hw {
                    self.rirb_rp = (self.rirb_rp + 1) % self.rirb_n;
                    let e = unsafe { core::ptr::read_volatile(self.rirb.add(self.rirb_rp as usize)) };
                    // skip unsolicited responses (bit 4 of the extended word)
                    if (e >> 32) & 0x10 == 0 {
                        out = Some(e as u32);
                    }
                }
                out.is_some()
            },
            50,
        );
        w8(self.base + RIRBSTS, 0x5);
        out
    }

    fn param(&mut self, nid: u8, p: u32) -> u32 {
        self.cmd(nid, 0xf00, p).unwrap_or(0)
    }

    fn conns(&mut self, nid: u8) -> Vec<u8> {
        let len = self.param(nid, 0x0e);
        let (long, n) = (len & 0x80 != 0, (len & 0x7f) as usize);
        let mut v = Vec::new();
        let per = if long { 2 } else { 4 };
        let mut i = 0;
        while i < n.min(32) {
            let r = self.cmd(nid, 0xf02, i as u32).unwrap_or(0);
            for k in 0..per {
                if i + k >= n {
                    break;
                }
                let e = if long { (r >> (16 * k)) & 0xffff } else { (r >> (8 * k)) & 0xff };
                let (range, id) = if long { (e & 0x8000 != 0, (e & 0x7fff) as u8) } else { (e & 0x80 != 0, (e & 0x7f) as u8) };
                if range {
                    if let Some(&prev) = v.last() {
                        for x in prev + 1..=id {
                            v.push(x);
                        }
                        continue;
                    }
                }
                v.push(id);
            }
            i += per;
        }
        v
    }

    fn wtype(&mut self, nid: u8) -> u32 {
        (self.param(nid, 0x09) >> 20) & 0xf
    }

    /// Find a path from `nid` back to a DAC (depth-first, at most 5 hops).
    fn route(&mut self, nid: u8, depth: usize, seen: &mut Vec<u8>) -> Option<Vec<u8>> {
        if depth > 5 || seen.contains(&nid) {
            return None;
        }
        seen.push(nid);
        for c in self.conns(nid) {
            match self.wtype(c) {
                0 => return Some(alloc::vec![nid, c]),
                2 | 3 => {
                    if let Some(mut p) = self.route(c, depth + 1, seen) {
                        p.insert(0, nid);
                        return Some(p);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Program a path (pin first, DAC last): selections and amplifiers.
    fn open_path(&mut self, path: &[u8]) {
        for w in 0..path.len() {
            let nid = path[w];
            let _ = self.cmd(nid, 0x705, 0); // power state D0
            let caps = self.param(nid, 0x09);
            if let Some(&next) = path.get(w + 1) {
                let cs = self.conns(nid);
                let idx = cs.iter().position(|&c| c == next).unwrap_or(0) as u32;
                let ty = (caps >> 20) & 0xf;
                if ty != 2 && cs.len() > 1 {
                    let _ = self.cmd(nid, 0x701, idx);
                }
                // input amp of a mixer: unmute the input we use, 0 dB
                if caps & (1 << 1) != 0 {
                    let ac = self.param(nid, 0x0d);
                    let gain = ac & 0x7f;
                    let _ = self.cmd(nid, 0x3, 0x7000 | idx << 8 | gain);
                }
            }
            // output amp: unmuted at 0 dB (the DAC's is the volume control)
            if caps & (1 << 2) != 0 {
                let ac = self.param(nid, 0x12);
                let _ = self.cmd(nid, 0x3, 0xb000 | (ac & 0x7f));
            }
        }
    }

    fn enable_pin(&mut self, o: &Output, on: bool) {
        let ctl = if !on { 0 } else if o.kind == "headphones" { 0xc0 } else { 0x40 };
        let _ = self.cmd(o.pin, 0x707, ctl);
        let pc = self.param(o.pin, 0x0c);
        if pc & (1 << 16) != 0 {
            let _ = self.cmd(o.pin, 0x70c, if on { 0x02 } else { 0 });
        }
    }

    fn jack_present(&mut self, pin: u8) -> bool {
        self.cmd(pin, 0xf09, 0).map(|v| v & 0x8000_0000 != 0).unwrap_or(false)
    }

    /// Headphones plugged in: speaker off. Called from poll() now and then.
    fn automute(&mut self) {
        let hp = self.outputs.iter().filter(|o| o.kind == "headphones" && o.jack).map(|o| o.pin).collect::<Vec<_>>();
        let plugged = hp.iter().any(|&p| self.jack_present(p));
        if plugged != self.muted_speaker {
            self.muted_speaker = plugged;
            for o in self.outputs.clone() {
                if o.kind == "speaker" {
                    self.enable_pin(&o, !plugged);
                }
            }
        }
    }

    fn set_volume(&mut self, pct: u8) {
        self.volume = pct.min(100);
        let dacs: Vec<u8> = self.outputs.iter().map(|o| o.dac).collect();
        for d in dacs {
            let ac = self.param(d, 0x12);
            let steps = (ac >> 8) & 0x7f;
            // perceptual: square the fraction
            let f = self.volume as u32 * self.volume as u32;
            let gain = steps * f / 10_000;
            let mute = if self.volume == 0 { 0x80 } else { 0 };
            let _ = self.cmd(d, 0x3, 0xb000 | mute | gain);
        }
    }

    fn start_stream(&mut self) {
        let sd = self.sd;
        // reset the stream
        w32(sd, r32(sd) & !0x2);
        wait(|| r32(sd) & 0x2 == 0, 10);
        w32(sd, r32(sd) | 0x1);
        wait(|| r32(sd) & 0x1 != 0, 10);
        w32(sd, r32(sd) & !0x1);
        wait(|| r32(sd) & 0x1 == 0, 10);
        // buffer descriptor list
        let bdl = alloc_bdl();
        let half = RING_BYTES / BDL_ENTRIES;
        for i in 0..BDL_ENTRIES {
            unsafe {
                let e = bdl.add(i * 2);
                *e = self.ring as u64 + (i * half) as u64;
                *e.add(1) = half as u64; // length, IOC=0
            }
        }
        w32(sd + 0x18, bdl as u64 as u32);
        w32(sd + 0x1c, (bdl as u64 >> 32) as u32);
        w32(sd + 0x08, RING_BYTES as u32);
        w16(sd + 0x0c, (BDL_ENTRIES - 1) as u16);
        w16(sd + 0x12, 0x0011); // 48 kHz, 16 bit, 2 channels
        w32(sd, (r32(sd) & !0x00f0_0000) | TAG << 20);
        let dacs: Vec<u8> = self.outputs.iter().map(|o| o.dac).collect();
        for d in dacs {
            let _ = self.cmd(d, 0x2, 0x0011);
            let _ = self.cmd(d, 0x706, TAG << 4);
        }
        self.wpos = 0;
        self.idle = 0;
        // prefill, then run
        self.fill(RING_FRAMES - 512);
        w32(sd, r32(sd) | 0x2);
        self.running = true;
    }

    fn stop_stream(&mut self) {
        w32(self.sd, r32(self.sd) & !0x2);
        self.running = false;
    }

    /// Hardware read position in frames.
    fn hw_pos(&self) -> usize {
        (r32(self.sd + 0x04) as usize / 4) % RING_FRAMES
    }

    /// Write up to `n` frames from the queue (silence when empty).
    fn fill(&mut self, n: usize) {
        let mut q = QUEUE.lock();
        for _ in 0..n {
            let (l, r) = match q.pop_front() {
                Some(f) => {
                    self.idle = 0;
                    f
                }
                None => {
                    self.idle += 1;
                    (0, 0)
                }
            };
            unsafe {
                core::ptr::write_volatile(self.ring.add(self.wpos * 2), l);
                core::ptr::write_volatile(self.ring.add(self.wpos * 2 + 1), r);
            }
            self.wpos = (self.wpos + 1) % RING_FRAMES;
        }
    }
}

fn alloc_bdl() -> *mut u64 {
    static BDL: IrqLock<u64> = IrqLock::new(0);
    let mut g = BDL.lock();
    if *g == 0 {
        *g = alloc_dma32(4096, 128).unwrap_or(0);
    }
    *g as *mut u64
}

fn kind_of(cfg: u32) -> Option<&'static str> {
    if cfg >> 30 == 1 {
        return None; // no physical connection
    }
    match (cfg >> 20) & 0xf {
        0x0 => Some("line out"),
        0x1 => Some("speaker"),
        0x2 => Some("headphones"),
        _ => None,
    }
}

fn setup(d: &Device) -> Result<Hda, String> {
    let base = d.bars[0] & !0xf;
    if base == 0 {
        return Err("no register BAR".into());
    }
    d.enable_bus_master();
    // Intel: traffic class 0 (TCSEL), as the HDA spec's PCI notes say
    let tcsel = d.read(0x44);
    d.write(0x44, tcsel & !0x7);
    // controller reset
    w32(base + GCTL, r32(base + GCTL) & !1);
    if !wait(|| r32(base + GCTL) & 1 == 0, 100) {
        return Err("controller did not enter reset".into());
    }
    crate::time::spin_us(100);
    w32(base + GCTL, r32(base + GCTL) | 1);
    if !wait(|| r32(base + GCTL) & 1 != 0, 100) {
        return Err("controller did not leave reset".into());
    }
    // codecs need 521 us after reset to announce themselves
    crate::time::spin_us(1000);
    let codecs = r16(base + STATESTS);
    let gcap = r16(base + GCAP);
    let iss = ((gcap >> 8) & 0xf) as u64;
    let oss = ((gcap >> 12) & 0xf) as u64;
    if oss == 0 {
        return Err("no output streams".into());
    }
    // CORB / RIRB
    w8(base + CORBCTL, 0);
    w8(base + RIRBCTL, 0);
    wait(|| r8(base + CORBCTL) & 2 == 0 && r8(base + RIRBCTL) & 2 == 0, 10);
    let size = |reg: u64| -> u16 {
        let cap = r8(base + reg) >> 4;
        let (code, n) = if cap & 4 != 0 { (2, 256) } else if cap & 2 != 0 { (1, 16) } else { (0, 2) };
        w8(base + reg, (r8(base + reg) & !3) | code);
        n
    };
    let corb_n = size(CORBSIZE);
    let rirb_n = size(RIRBSIZE);
    let corb = alloc_dma32(4096, 128).ok_or("out of memory")?;
    let rirb = alloc_dma32(4096, 128).ok_or("out of memory")?;
    w32(base + CORBLBASE, corb as u32);
    w32(base + CORBUBASE, (corb >> 32) as u32);
    w32(base + RIRBLBASE, rirb as u32);
    w32(base + RIRBUBASE, (rirb >> 32) as u32);
    // reset the CORB read pointer
    w16(base + CORBRP, 0x8000);
    wait(|| r16(base + CORBRP) & 0x8000 != 0, 10);
    w16(base + CORBRP, 0);
    wait(|| r16(base + CORBRP) & 0x8000 == 0, 10);
    w16(base + CORBWP, 0);
    w16(base + RIRBWP, 0x8000);
    w16(base + RINTCNT, 1);
    w8(base + CORBCTL, 2);
    // DMA on + response "interrupt" flag (the global interrupt enable stays
    // off, so nothing fires; some controllers pause the CORB until the flag
    // is set and cleared, as Linux does)
    w8(base + RIRBCTL, 3);
    let ring = alloc_dma32(RING_BYTES as u64, 4096).ok_or("out of memory")?;
    let mut h = Hda {
        base,
        pci: (d.bus, d.dev, d.func),
        corb: corb as *mut u32,
        rirb: rirb as *mut u64,
        corb_n,
        rirb_n,
        rirb_rp: 0,
        codec: 0,
        vendor: 0,
        afg: 0,
        outputs: Vec::new(),
        sd: base + 0x80 + 0x20 * iss,
        ring: ring as *mut i16,
        running: false,
        wpos: 0,
        idle: 0,
        volume: 60,
        muted_speaker: false,
        err: None,
    };
    // the first codec with an audio function group and an output path
    for cad in 0..15u8 {
        if codecs & (1 << cad) == 0 {
            continue;
        }
        h.codec = cad;
        let vendor = h.param(0, 0);
        let sub = h.param(0, 0x04);
        let (start, n) = ((sub >> 16) as u8, (sub & 0xff) as u8);
        for fg in start..start.saturating_add(n) {
            if h.param(fg, 0x05) & 0xff != 1 {
                continue;
            }
            h.afg = fg;
            h.vendor = vendor;
            let _ = h.cmd(fg, 0x705, 0); // function group to D0
            crate::time::spin_us(1000);
            let ws = h.param(fg, 0x04);
            let (ws0, wn) = ((ws >> 16) as u8, (ws & 0xff) as u8);
            let mut outs = Vec::new();
            for nid in ws0..ws0.saturating_add(wn) {
                if h.wtype(nid) != 4 {
                    continue;
                }
                let pc = h.param(nid, 0x0c);
                if pc & (1 << 4) == 0 {
                    continue; // not output capable
                }
                let cfg = h.cmd(nid, 0xf1c, 0).unwrap_or(0);
                let Some(kind) = kind_of(cfg) else { continue };
                let mut seen = Vec::new();
                if let Some(path) = h.route(nid, 0, &mut seen) {
                    let dac = *path.last().unwrap();
                    outs.push(Output { pin: nid, kind, dac, path, jack: cfg >> 30 == 0 && pc & (1 << 2) != 0 });
                }
            }
            if !outs.is_empty() {
                h.outputs = outs;
                break;
            }
        }
        if !h.outputs.is_empty() {
            break;
        }
    }
    if h.outputs.is_empty() {
        return Err(format!("no codec with an output path (codec mask {:#x})", codecs));
    }
    for o in h.outputs.clone() {
        h.open_path(&o.path);
        h.enable_pin(&o, true);
    }
    h.automute();
    let vol = crate::sys::config::get("volume").and_then(|v| v.parse().ok()).unwrap_or(60);
    h.set_volume(vol);
    if let Err(e) = selftest() {
        crate::warn!("hda: self-test FAILED: {}", e);
    }
    Ok(h)
}

pub fn init() {
    let m = crate::hw::machine();
    for d in m.pci.iter().filter(|d| d.class == 0x04 && d.subclass == 0x03) {
        match setup(d) {
            Ok(h) => {
                let outs: Vec<String> = h.outputs.iter().map(|o| format!("{} (pin {:#x} <- dac {:#x})", o.kind, o.pin, o.dac)).collect();
                crate::info!("hda: codec {:08x} at {}, outputs: {}", h.vendor, h.codec, outs.join(", "));
                *HDA.lock() = Some(h);
                return;
            }
            Err(e) => crate::info!("hda {:02x}:{:02x}.{}: {}", d.bus, d.dev, d.func, e),
        }
    }
}

pub fn owns(d: &Device) -> bool {
    HDA.lock().as_ref().map(|h| h.pci == (d.bus, d.dev, d.func)).unwrap_or(false)
}

pub fn present() -> bool {
    HDA.lock().is_some()
}

/// Keep the DMA ring filled; stop the stream after a second of silence.
pub fn poll() {
    let mut g = HDA.lock();
    let Some(h) = g.as_mut() else { return };
    if !h.running {
        if !QUEUE.lock().is_empty() {
            h.automute();
            h.start_stream();
        }
        return;
    }
    let hw = h.hw_pos();
    // free frames between our write position and the hardware's read
    // position, keeping a small guard
    let free = (hw + RING_FRAMES - h.wpos) % RING_FRAMES;
    if free > 256 {
        h.fill(free - 256);
    }
    if h.idle > RING_FRAMES * 2 {
        h.stop_stream();
    }
}

/// Queue 48 kHz stereo frames.
pub fn play(frames: impl IntoIterator<Item = (i16, i16)>) -> Result<(), String> {
    if !present() {
        return Err("no sound device".into());
    }
    QUEUE.lock().extend(frames);
    Ok(())
}

pub fn stop() {
    QUEUE.lock().clear();
}

pub fn queued_ms() -> u64 {
    QUEUE.lock().len() as u64 * 1000 / RATE as u64
}

pub fn volume() -> u8 {
    HDA.lock().as_ref().map(|h| h.volume).unwrap_or(0)
}

pub fn set_volume(pct: u8) -> Result<(), String> {
    let mut g = HDA.lock();
    let h = g.as_mut().ok_or("no sound device")?;
    h.set_volume(pct);
    crate::sys::config::apply("volume", &format!("{}", h.volume));
    Ok(())
}

/// A short test melody (C-E-G-C), soft attack and release.
pub fn chime() -> Result<(), String> {
    let notes = [523.25f32, 659.25, 783.99, 1046.5];
    let mut v = Vec::new();
    for (i, f) in notes.iter().enumerate() {
        let len = if i == 3 { RATE as usize * 6 / 10 } else { RATE as usize / 6 };
        v.extend(tone(*f, len, 0.35));
    }
    play(v)
}

/// A sine tone with a 5 ms attack and a 30 ms release.
pub fn tone(freq: f32, frames: usize, amp: f32) -> Vec<(i16, i16)> {
    let mut v = Vec::with_capacity(frames);
    let step = freq / RATE as f32;
    let (att, rel) = (RATE as usize / 200, RATE as usize * 3 / 100);
    let mut ph = 0.0f32;
    for i in 0..frames {
        let env = if i < att { i as f32 / att as f32 } else if i + rel > frames { (frames - i) as f32 / rel as f32 } else { 1.0 };
        let s = sin_turns(ph) * amp * env * 32767.0;
        ph += step;
        if ph >= 1.0 {
            ph -= 1.0;
        }
        v.push((s as i16, s as i16));
    }
    v
}

/// sin(2*pi*x) for x in [0, 1) (no libm in the kernel).
fn sin_turns(x: f32) -> f32 {
    // reduce to [-0.5, 0.5) and use a 7th-order odd polynomial on the angle
    let x = if x >= 0.5 { x - 1.0 } else { x };
    let t = x * core::f32::consts::TAU;
    // fold to [-pi/2, pi/2]
    let t = if t > core::f32::consts::FRAC_PI_2 { core::f32::consts::PI - t } else if t < -core::f32::consts::FRAC_PI_2 { -core::f32::consts::PI - t } else { t };
    let t2 = t * t;
    t * (1.0 - t2 / 6.0 * (1.0 - t2 / 20.0 * (1.0 - t2 / 42.0)))
}

/// Decode a WAV file (PCM 8/16/24-bit, any rate, mono or stereo) into
/// 48 kHz stereo frames (linear resampling).
pub fn decode_wav(d: &[u8]) -> Result<Vec<(i16, i16)>, String> {
    if d.len() < 12 || &d[..4] != b"RIFF" || &d[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let (mut fmt, mut data) = (None, None);
    let mut i = 12;
    while i + 8 <= d.len() {
        let id = &d[i..i + 4];
        let len = u32::from_le_bytes([d[i + 4], d[i + 5], d[i + 6], d[i + 7]]) as usize;
        let body = &d[i + 8..(i + 8 + len).min(d.len())];
        match id {
            b"fmt " => fmt = Some(body),
            b"data" => data = Some(body),
            _ => {}
        }
        i += 8 + len + (len & 1);
    }
    let f = fmt.ok_or("WAV without a format")?;
    let data = data.ok_or("WAV without data")?;
    if f.len() < 16 {
        return Err("WAV format too short".into());
    }
    let tag = u16::from_le_bytes([f[0], f[1]]);
    let ch = u16::from_le_bytes([f[2], f[3]]) as usize;
    let rate = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
    let bits = u16::from_le_bytes([f[14], f[15]]) as usize;
    if !(tag == 1 || tag == 0xfffe) || ch == 0 || ch > 8 || rate == 0 || !matches!(bits, 8 | 16 | 24) {
        return Err(format!("unsupported WAV: format {}, {} channels, {} bit", tag, ch, bits));
    }
    let bps = bits / 8;
    let frame = bps * ch;
    let sample = |b: &[u8]| -> i32 {
        match bps {
            1 => (b[0] as i32 - 128) << 8,
            2 => i16::from_le_bytes([b[0], b[1]]) as i32,
            _ => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 16),
        }
    };
    let src: Vec<(i32, i32)> = data
        .chunks_exact(frame)
        .map(|fr| {
            let l = sample(&fr[..bps]);
            let r = if ch > 1 { sample(&fr[bps..2 * bps]) } else { l };
            (l, r)
        })
        .collect();
    if src.is_empty() {
        return Ok(Vec::new());
    }
    if rate == RATE {
        return Ok(src.iter().map(|&(l, r)| (l as i16, r as i16)).collect());
    }
    let n = (src.len() as u64 * RATE as u64 / rate as u64) as usize;
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        let pos = k as u64 * rate as u64;
        let (j, frac) = ((pos / RATE as u64) as usize, (pos % RATE as u64) as i32);
        let a = src[j.min(src.len() - 1)];
        let b = src[(j + 1).min(src.len() - 1)];
        let w = RATE as i32;
        let mixi = |x: i32, y: i32| ((x as i64 * (w - frac) as i64 + y as i64 * frac as i64) / w as i64) as i16;
        out.push((mixi(a.0, b.0), mixi(a.1, b.1)));
    }
    Ok(out)
}

/// Status lines for the `sound` command.
pub fn describe() -> Vec<String> {
    let mut g = HDA.lock();
    let Some(h) = g.as_mut() else { return alloc::vec![String::from("no HD Audio controller with a usable codec")] };
    let mut v = alloc::vec![format!("HD Audio codec {:08x} ({}), volume {}%", h.vendor, codec_name(h.vendor), h.volume)];
    for o in h.outputs.clone() {
        let plugged = if o.jack { if h.jack_present(o.pin) { ", plugged in" } else { ", nothing plugged in" } } else { "" };
        let off = if o.kind == "speaker" && h.muted_speaker { " (muted: headphones in)" } else { "" };
        v.push(format!("  {}: pin {:#04x}, path {:02x?}{}{}", o.kind, o.pin, o.path, plugged, off));
    }
    v.push(format!("  stream {}, {} ms queued", if h.running { "running" } else { "idle" }, queued_ms()));
    if let Some(e) = &h.err {
        v.push(format!("  last error: {}", e));
    }
    v
}

fn codec_name(v: u32) -> String {
    match v >> 16 {
        0x10ec => format!("Realtek ALC{:x}", v & 0xffff),
        0x8086 => String::from("Intel"),
        0x1af4 => String::from("QEMU"),
        0x14f1 => String::from("Conexant"),
        0x111d | 0x8384 => String::from("IDT/Sigmatel"),
        _ => String::from("unknown vendor"),
    }
}

/// Self-test of the pure parts (WAV decoding, resampling, tone).
pub fn selftest() -> Result<(), String> {
    let mut w = Vec::new();
    let samples: [i16; 4] = [1000, -1000, 2000, -2000];
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36u32 + 8).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&24000u32.to_le_bytes());
    w.extend_from_slice(&48000u32.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&8u32.to_le_bytes());
    for s in samples {
        w.extend_from_slice(&s.to_le_bytes());
    }
    let f = decode_wav(&w)?;
    if f.len() != 8 || f[0] != (1000, 1000) || f[1] != (0, 0) || f[2] != (-1000, -1000) {
        return Err(format!("wav decode/resample gave {:?}", f));
    }
    let t = tone(1000.0, 48, 1.0);
    // 1 kHz at 48 kHz: sample 12 is the peak (before the 5 ms attack ends: scaled)
    let peak = sin_turns(0.25);
    if (peak - 1.0).abs() > 1e-3 || sin_turns(0.0).abs() > 1e-6 || (sin_turns(0.75) + 1.0).abs() > 1e-3 || t.len() != 48 {
        return Err("sine approximation".into());
    }
    Ok(())
}
