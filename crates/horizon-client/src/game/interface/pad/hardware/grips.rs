//! Vibration for a pad without an output of its own (docs/controllers.md "Rumble"): gilrs' force
//! feedback, or on Linux the pad's event device itself where gilrs offers none.
use super::{PadId, describe, play_pulse};
use horizon_client::gamepad::Pulse;
use std::time::Instant;

/// How a pad vibrates, found at its first vibration.
enum Path {
    Gilrs,
    #[cfg(target_os = "linux")]
    Evdev(horizon_dualsense::evdev::Link),
    /// Nothing reaches it; the log has said why.
    None,
}

#[derive(Default)]
pub(super) struct Grips {
    paths: Vec<(PadId, Path)>,
    /// Gilrs' vibrations playing (an effect stops when dropped) and when they end.
    playing: Vec<(PadId, gilrs::ff::Effect, Instant)>,
}

impl Grips {
    /// Play `pulse` on pad `id`. The first one logs how the pad vibrates, or why it doesn't.
    pub(super) fn play(&mut self, gilrs: &mut gilrs::Gilrs, id: PadId, pulse: Pulse) {
        // A pad that went away unseen (another reader had it) is looked for again.
        #[cfg(target_os = "linux")]
        self.paths
            .retain(|(pad, path)| *pad != id || !matches!(path, Path::Evdev(link) if link.ended()));
        let index = match self.paths.iter().position(|(pad, _)| *pad == id) {
            Some(index) => index,
            None => {
                let Some(pad) = gilrs.connected_gamepad(id) else {
                    return;
                };
                self.paths.push((id, find_path(&pad)));
                self.paths.len() - 1
            }
        };
        match &self.paths[index].1 {
            Path::Gilrs => match play_pulse(gilrs, id, pulse) {
                Some((effect, end)) => self.playing.push((id, effect, end)),
                // The log has said why.
                None => self.paths[index].1 = Path::None,
            },
            #[cfg(target_os = "linux")]
            Path::Evdev(link) => link.play(horizon_dualsense::evdev::Pulse {
                strong: magnitude(pulse.strong),
                weak: magnitude(pulse.weak),
                length: std::time::Duration::from_millis(u64::from(pulse.millis)),
            }),
            Path::None => {}
        }
    }

    /// Let gilrs' finished vibrations go.
    pub(super) fn retain_playing(&mut self, now: Instant) {
        self.playing.retain(|(_, _, end)| *end > now);
    }

    /// Stop what plays on the pads `on` picks. They stay open for the next vibration.
    pub(super) fn stop(&mut self, on: impl Fn(PadId) -> bool) {
        self.playing.retain(|(pad, ..)| !on(*pad));
        #[cfg(target_os = "linux")]
        for (pad, path) in &self.paths {
            if let Path::Evdev(link) = path
                && on(*pad)
            {
                link.stop();
            }
        }
    }

    /// Pad `id` went away: its id and its event device may name another one next.
    pub(super) fn gone(&mut self, id: PadId) {
        self.paths.retain(|(pad, _)| *pad != id);
    }

    /// Stop everything and let every pad go.
    pub(super) fn clear(&mut self) {
        self.paths.clear();
        self.playing.clear();
    }
}

fn find_path(pad: &gilrs::Gamepad) -> Path {
    if pad.is_ff_supported() {
        log::info!("Controller vibration: {}: gilrs", describe(pad));
        return Path::Gilrs;
    }
    #[cfg(target_os = "linux")]
    let refused = {
        use gilrs::LinuxGamepadExt as _;
        let device = pad.devpath();
        if horizon_dualsense::output_allowed() {
            let ids = pad.vendor_id().zip(pad.product_id());
            match horizon_dualsense::evdev::Link::open(device, ids, pad.os_name()) {
                Ok(link) => {
                    log::info!(
                        "Controller vibration: {}: FF_RUMBLE on {}",
                        describe(pad),
                        device.display()
                    );
                    return Path::Evdev(link);
                }
                Err(e) => format!("{}: {e}", device.display()),
            }
        } else {
            format!("{}=0", horizon_dualsense::OUTPUT_SWITCH)
        }
    };
    #[cfg(not(target_os = "linux"))]
    let refused = "gilrs offers no force feedback";
    log::info!(
        "Controller vibration: {}: no force feedback ({refused})",
        describe(pad)
    );
    Path::None
}

#[cfg(target_os = "linux")]
fn magnitude(level: f32) -> u16 {
    (level.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16
}
