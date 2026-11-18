use midir::{Ignore, MidiIO, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MidiEvent {
    NoteOn { channel: u8, note: u8, velocity: u8 },
    NoteOff { channel: u8, note: u8 },
    Clock,
    Start,
    Stop,
}

pub trait MidiSink: Send + Sync {
    fn send_note_on(&self, channel: u8, note: u8, velocity: u8);
    fn send_note_off(&self, channel: u8, note: u8);
    fn send_clock(&self);
    fn send_start(&self);
    fn send_stop(&self);
    fn port_name(&self) -> &str;
}

/// Records MIDI events in memory for offline tests and `--dry-run` development.
#[derive(Debug, Default, Clone)]
pub struct DryRunMidiSink {
    pub events: Arc<Mutex<Vec<MidiEvent>>>,
    pub log_notes: bool,
}

impl DryRunMidiSink {
    pub fn new(log_notes: bool) -> Self {
        Self {
            events: Arc::new(Mutex::new(Vec::new())),
            log_notes,
        }
    }

    #[cfg(test)]
    pub fn take_events(&self) -> Vec<MidiEvent> {
        let mut guard = self.events.lock().unwrap();
        std::mem::take(&mut *guard)
    }
}

impl MidiSink for DryRunMidiSink {
    fn send_note_on(&self, channel: u8, note: u8, velocity: u8) {
        if self.log_notes {
            eprintln!("[dry-run midi] NoteOn  ch={} note={} vel={}", channel + 1, note, velocity);
        }
        self.events
            .lock()
            .unwrap()
            .push(MidiEvent::NoteOn { channel, note, velocity });
    }

    fn send_note_off(&self, channel: u8, note: u8) {
        self.events
            .lock()
            .unwrap()
            .push(MidiEvent::NoteOff { channel, note });
    }

    fn send_clock(&self) {
        self.events.lock().unwrap().push(MidiEvent::Clock);
    }

    fn send_start(&self) {
        if self.log_notes {
            eprintln!("[dry-run midi] Start");
        }
        self.events.lock().unwrap().push(MidiEvent::Start);
    }

    fn send_stop(&self) {
        if self.log_notes {
            eprintln!("[dry-run midi] Stop");
        }
        self.events.lock().unwrap().push(MidiEvent::Stop);
    }

    fn port_name(&self) -> &str {
        "dry-run"
    }
}

fn list_io_ports<T: MidiIO>(io: &T) -> Vec<String> {
    io.ports()
        .iter()
        .filter_map(|p| io.port_name(p).ok())
        .collect()
}

fn select_io_port<T: MidiIO>(
    io: &T,
    port_filter: Option<&str>,
    direction: &str,
) -> Result<(T::Port, String), String> {
    let ports = io.ports();
    if ports.is_empty() {
        return Err(format!("no MIDI {direction} ports found"));
    }

    let needle = port_filter.unwrap_or("drumbrute").to_lowercase();
    let chosen = ports
        .into_iter()
        .find(|p| {
            io.port_name(p)
                .map(|n| n.to_lowercase().contains(&needle))
                .unwrap_or(false)
        })
        .or_else(|| {
            if port_filter.is_none() {
                io.ports().into_iter().next()
            } else {
                None
            }
        })
        .ok_or_else(|| {
            format!(
                "no MIDI {direction} port matching '{}'; available: {:?}",
                port_filter.unwrap_or("drumbrute"),
                list_io_ports(io)
            )
        })?;

    let name = io.port_name(&chosen).unwrap_or_else(|_| "unknown".into());
    Ok((chosen, name))
}

/// Real hardware USB-MIDI / DIN-MIDI output using `midir`.
pub struct MidirSink {
    conn: Mutex<MidiOutputConnection>,
    name: String,
}

impl MidirSink {
    pub fn list_ports() -> Result<Vec<String>, String> {
        let midi_out = MidiOutput::new("drumbrute-mcp-list").map_err(|e| e.to_string())?;
        Ok(list_io_ports(&midi_out))
    }

    pub fn connect(port_filter: Option<&str>) -> Result<Self, String> {
        let midi_out = MidiOutput::new("drumbrute-mcp").map_err(|e| e.to_string())?;
        let (chosen, name) = select_io_port(&midi_out, port_filter, "output")?;
        let conn = midi_out
            .connect(&chosen, "drumbrute-out")
            .map_err(|e| format!("failed to connect to MIDI output port '{name}': {e}"))?;

        Ok(Self {
            conn: Mutex::new(conn),
            name,
        })
    }

    fn send_raw(&self, msg: &[u8]) {
        if let Ok(mut conn) = self.conn.lock() {
            let _ = conn.send(msg);
        }
    }
}

impl MidiSink for MidirSink {
    fn send_note_on(&self, channel: u8, note: u8, velocity: u8) {
        let status = 0x90 | (channel & 0x0F);
        self.send_raw(&[status, note & 0x7F, velocity & 0x7F]);
    }

    fn send_note_off(&self, channel: u8, note: u8) {
        let status = 0x80 | (channel & 0x0F);
        self.send_raw(&[status, note & 0x7F, 0]);
    }

    fn send_clock(&self) {
        self.send_raw(&[0xF8]);
    }

    fn send_start(&self) {
        self.send_raw(&[0xFA]);
    }

    fn send_stop(&self) {
        self.send_raw(&[0xFC]);
    }

    fn port_name(&self) -> &str {
        &self.name
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidiClockMsg {
    Pulse(Instant),
    Start,
    Continue,
    Stop,
}

/// Adaptive EMA smoother converting 24-PPQN MIDI Clock intervals into a stable BPM.
#[derive(Debug, Default)]
pub struct MidiClockTracker {
    last_pulse: Option<Instant>,
    smoothed_pulse_us: Option<f64>,
}

impl MidiClockTracker {
    pub fn on_pulse(&mut self, now: Instant) -> Option<f64> {
        let Some(prev) = self.last_pulse else {
            self.last_pulse = Some(now);
            return None;
        };
        self.last_pulse = Some(now);

        let dt_us = now.saturating_duration_since(prev).as_secs_f64() * 1_000_000.0;
        // Reject impossible spikes (<4ms => >625 BPM) or long pauses (>150ms => <16.7 BPM).
        if !(4_000.0..=150_000.0).contains(&dt_us) {
            self.smoothed_pulse_us = None;
            return None;
        }

        let next_us = match self.smoothed_pulse_us {
            Some(prev_us) => {
                // Track deliberate knob sweeps faster while damping ±1ms USB-MIDI frame jitter.
                let rel_diff = (dt_us - prev_us).abs() / prev_us;
                let alpha = if rel_diff > 0.05 { 0.35 } else { 0.12 };
                prev_us * (1.0 - alpha) + dt_us * alpha
            }
            None => dt_us,
        };
        self.smoothed_pulse_us = Some(next_us);

        let bpm = (60_000_000.0 / (24.0 * next_us)).clamp(40.0, 240.0);
        Some(bpm)
    }
}

/// Real hardware USB-MIDI / DIN-MIDI clock input using `midir`.
pub struct MidirInput {
    _conn: MidiInputConnection<mpsc::Sender<MidiClockMsg>>,
    name: String,
}

impl MidirInput {
    pub fn list_ports() -> Result<Vec<String>, String> {
        let midi_in = MidiInput::new("drumbrute-mcp-in-list").map_err(|e| e.to_string())?;
        Ok(list_io_ports(&midi_in))
    }

    pub fn connect(
        port_filter: Option<&str>,
        tx: mpsc::Sender<MidiClockMsg>,
    ) -> Result<Self, String> {
        let mut midi_in = MidiInput::new("drumbrute-mcp-in").map_err(|e| e.to_string())?;
        midi_in.ignore(Ignore::None);
        let (chosen, name) = select_io_port(&midi_in, port_filter, "input")?;
        let conn = midi_in
            .connect(
                &chosen,
                "drumbrute-in",
                move |_stamp_us, msg, sender| {
                    let now = Instant::now();
                    for &byte in msg {
                        let ev = match byte {
                            0xF8 => MidiClockMsg::Pulse(now),
                            0xFA => MidiClockMsg::Start,
                            0xFB => MidiClockMsg::Continue,
                            0xFC => MidiClockMsg::Stop,
                            _ => continue,
                        };
                        let _ = sender.send(ev);
                    }
                },
                tx,
            )
            .map_err(|e| format!("failed to connect to MIDI input port '{name}': {e}"))?;

        Ok(Self { _conn: conn, name })
    }

    pub fn port_name(&self) -> &str {
        &self.name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn clock_tracker_smooths_jitter_and_tracks_tempo() {
        let mut tracker = MidiClockTracker::default();
        let start = Instant::now();
        // 128 BPM at 24 PPQN = 19,531.25 us per pulse.
        let base_us = 60_000_000.0 / (128.0 * 24.0);
        let mut t = start;
        assert!(tracker.on_pulse(t).is_none());

        let jitter_us = [900.0, -850.0, 600.0, -700.0, 350.0, -250.0];
        let mut last_bpm = 0.0;
        for i in 1..=48 {
            let j = jitter_us[i % jitter_us.len()];
            t += Duration::from_secs_f64((base_us + j) / 1_000_000.0);
            if let Some(bpm) = tracker.on_pulse(t) {
                last_bpm = bpm;
            }
        }
        assert!(
            (last_bpm - 128.0).abs() < 0.8,
            "expected ~128.0 BPM, got {last_bpm}"
        );

        // Long gap (>150ms) resets tracker cleanly without polluting BPM.
        t += Duration::from_millis(400);
        assert!(tracker.on_pulse(t).is_none());
    }
}
