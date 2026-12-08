//! Pen pressure from drawing tablets (Wacom, Huion, XP-Pen, ...).
//!
//! winit doesn't pass tablet pressure through on Linux/X11, so a background thread opens its
//! own X connection and listens to XInput2 *raw* events from every device. Devices that have
//! an "Abs Pressure" axis are tablets; their pressure, scaled to 0..1, is published here and
//! the brush uses it while the pen is down. On other platforms (and Wayland) pressure still
//! comes in through egui's touch events where the windowing layer reports it.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Default)]
struct Shared {
    /// pressure 0..1 as f32 bits
    pressure: AtomicU32,
    /// when it was last updated (ms since the epoch); 0 = never
    at_ms: AtomicU64,
    /// number of pressure-capable devices seen
    devices: AtomicU32,
}

#[derive(Clone, Default)]
pub struct Tablet(Arc<Shared>);

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

impl Tablet {
    /// Start listening (no-op where unsupported).
    pub fn start() -> Self {
        let t = Tablet::default();
        #[cfg(target_os = "linux")]
        if std::env::var_os("DISPLAY").is_some() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            let shared = t.0.clone();
            let _ = std::thread::Builder::new().name("tablet".into()).spawn(move || {
                if let Err(e) = x11::run(&shared) {
                    eprintln!("tablet pressure unavailable: {e}");
                }
            });
        }
        t
    }

    /// The pen's pressure 0..1 if a tablet reported it within the last `fresh`.
    pub fn pressure(&self, fresh: Duration) -> Option<f32> {
        let at = self.0.at_ms.load(Ordering::Relaxed);
        if at == 0 || now_ms().saturating_sub(at) > fresh.as_millis() as u64 {
            return None;
        }
        Some(f32::from_bits(self.0.pressure.load(Ordering::Relaxed)))
    }

    /// How many connected devices report pressure.
    pub fn devices(&self) -> u32 {
        self.0.devices.load(Ordering::Relaxed)
    }
}

impl Shared {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))] // only the X11 reader publishes
    fn publish(&self, p: f32) {
        self.pressure.store(p.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        self.at_ms.store(now_ms(), Ordering::Relaxed);
    }
}

/// A raw event lists values only for the axes set in its bit mask, in axis order: the value of
/// axis `axis` is at the index of its bit among the set bits.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // used by the X11 reader; tested everywhere
pub fn axis_value(mask: &[u32], values: &[f64], axis: u16) -> Option<f64> {
    let (word, bit) = (axis as usize / 32, axis as u32 % 32);
    if mask.get(word)? & (1 << bit) == 0 {
        return None;
    }
    let before: u32 = mask[..word].iter().map(|w| w.count_ones()).sum::<u32>() + (mask[word] & ((1u32 << bit) - 1)).count_ones();
    values.get(before as usize).copied()
}

#[cfg(target_os = "linux")]
mod x11 {
    use super::Shared;
    use std::collections::HashMap;
    use std::sync::atomic::Ordering;
    use x11rb::connection::Connection;
    use x11rb::protocol::xinput::{self, ConnectionExt as _, DeviceClassData, Fp3232, XIEventMask};
    use x11rb::protocol::xproto::ConnectionExt as _;
    use x11rb::protocol::Event;

    fn fp(v: &Fp3232) -> f64 {
        v.integral as f64 + v.frac as f64 / 4294967296.0
    }

    /// device id → (pressure axis number, min, max)
    type Axes = HashMap<u16, (u16, f64, f64)>;

    fn pressure_axes(conn: &impl Connection) -> Result<Axes, Box<dyn std::error::Error>> {
        let mut out = Axes::new();
        let reply = conn.xinput_xi_query_device(0u16)?.reply()?;
        for dev in reply.infos {
            for class in &dev.classes {
                if let DeviceClassData::Valuator(v) = &class.data {
                    if v.label == 0 {
                        continue;
                    }
                    let name = conn.get_atom_name(v.label)?.reply()?.name;
                    if String::from_utf8_lossy(&name).eq_ignore_ascii_case("Abs Pressure") {
                        let (lo, hi) = (fp(&v.min), fp(&v.max));
                        if hi > lo {
                            out.insert(dev.deviceid, (v.number, lo, hi));
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    pub fn run(shared: &Shared) -> Result<(), Box<dyn std::error::Error>> {
        let (conn, screen) = x11rb::connect(None)?;
        let v = conn.xinput_xi_query_version(2, 2)?.reply()?;
        if (v.major_version, v.minor_version) < (2, 1) {
            return Err("XInput 2.1 or newer is needed for raw events".into());
        }
        let root = conn.setup().roots[screen].root;
        let mut axes = pressure_axes(&conn)?;
        shared.devices.store(axes.len() as u32, Ordering::Relaxed);
        // raw events come from every device, whatever window has the focus
        let mask = XIEventMask::RAW_MOTION | XIEventMask::RAW_BUTTON_PRESS | XIEventMask::RAW_BUTTON_RELEASE | XIEventMask::HIERARCHY;
        conn.xinput_xi_select_events(root, &[xinput::EventMask { deviceid: 0, mask: vec![mask] }])?;
        conn.flush()?;
        loop {
            match conn.wait_for_event()? {
                Event::XinputRawMotion(e) | Event::XinputRawButtonPress(e) => {
                    if let Some(&(axis, lo, hi)) = axes.get(&e.sourceid).or(axes.get(&e.deviceid)) {
                        let vals: Vec<f64> = e.axisvalues_raw.iter().map(fp).collect();
                        if let Some(raw) = super::axis_value(&e.valuator_mask, &vals, axis) {
                            shared.publish(((raw - lo) / (hi - lo)) as f32);
                        }
                    }
                }
                Event::XinputRawButtonRelease(e) if axes.contains_key(&e.sourceid) || axes.contains_key(&e.deviceid) => shared.publish(0.0),
                // a tablet plugged in or out
                Event::XinputHierarchy(_) => {
                    axes = pressure_axes(&conn)?;
                    shared.devices.store(axes.len() as u32, Ordering::Relaxed);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_right_axis_from_a_sparse_mask() {
        // axes 0, 1 and 2 set (x, y, pressure)
        assert_eq!(axis_value(&[0b111], &[10.0, 20.0, 512.0], 2), Some(512.0));
        // only y and pressure in this event
        assert_eq!(axis_value(&[0b110], &[20.0, 300.0], 2), Some(300.0));
        // pressure not in the event
        assert_eq!(axis_value(&[0b011], &[1.0, 2.0], 2), None);
        // axis in the second mask word
        assert_eq!(axis_value(&[0b1, 0b10], &[1.0, 7.0], 33), Some(7.0));
    }
}
