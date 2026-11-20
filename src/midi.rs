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
    SysEx(Vec<u8>),
}

pub trait MidiSink: Send + Sync {
    fn send_note_on(&self, channel: u8, note: u8, velocity: u8);
    fn send_note_off(&self, channel: u8, note: u8);
    fn send_clock(&self);
    fn send_start(&self);
    fn send_stop(&self);
    fn send_sysex(&self, data: &[u8]);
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

    fn send_sysex(&self, data: &[u8]) {
        if self.log_notes {
            let hex: Vec<String> = data.iter().map(|b| format!("{b:02X}")).collect();
            eprintln!("[dry-run midi] SysEx {}", hex.join(" "));
        }
        self.events
            .lock()
            .unwrap()
            .push(MidiEvent::SysEx(data.to_vec()));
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

    fn send_sysex(&self, data: &[u8]) {
        self.send_raw(data);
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MmcCommand {
    Stop,
    Play,
    RecordStart,
    RecordExit,
    Pause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidiInputMsg {
    Clock(MidiClockMsg),
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    ControlChange {
        channel: u8,
        controller: u8,
        value: u8,
    },
    Mmc(MmcCommand),
}

/// Decode a raw MIDI packet into clock/transport, note-on, CC, and MMC SysEx events.
pub fn parse_midi_input(msg: &[u8], now: Instant) -> Vec<MidiInputMsg> {
    let mut out = Vec::new();
    let mut non_rt = Vec::with_capacity(msg.len());

    for &byte in msg {
        match byte {
            0xF8 => out.push(MidiInputMsg::Clock(MidiClockMsg::Pulse(now))),
            0xFA => out.push(MidiInputMsg::Clock(MidiClockMsg::Start)),
            0xFB => out.push(MidiInputMsg::Clock(MidiClockMsg::Continue)),
            0xFC => out.push(MidiInputMsg::Clock(MidiClockMsg::Stop)),
            _ => non_rt.push(byte),
        }
    }

    if non_rt.first() == Some(&0xF0) {
        // MMC SysEx: F0 7F <device_id> 06 <cmd> F7
        if non_rt.len() == 6 && non_rt[1] == 0x7F && non_rt[3] == 0x06 && non_rt[5] == 0xF7 {
            let cmd = match non_rt[4] {
                0x01 => Some(MmcCommand::Stop),
                0x02 => Some(MmcCommand::Play),
                0x06 => Some(MmcCommand::RecordStart),
                0x07 => Some(MmcCommand::RecordExit),
                0x09 => Some(MmcCommand::Pause),
                _ => None,
            };
            if let Some(c) = cmd {
                out.push(MidiInputMsg::Mmc(c));
            }
        }
        return out;
    }

    if non_rt.len() >= 3 {
        let status = non_rt[0] & 0xF0;
        let channel = non_rt[0] & 0x0F;
        let d1 = non_rt[1] & 0x7F;
        let d2 = non_rt[2] & 0x7F;
        match status {
            0x90 if d2 > 0 => out.push(MidiInputMsg::NoteOn {
                channel,
                note: d1,
                velocity: d2,
            }),
            0xB0 => out.push(MidiInputMsg::ControlChange {
                channel,
                controller: d1,
                value: d2,
            }),
            _ => {}
        }
    }

    out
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

/// Real hardware USB-MIDI / DIN-MIDI input using `midir`.
pub struct MidirInput {
    _conn: MidiInputConnection<mpsc::Sender<MidiInputMsg>>,
    name: String,
}

impl MidirInput {
    pub fn list_ports() -> Result<Vec<String>, String> {
        let midi_in = MidiInput::new("drumbrute-mcp-in-list").map_err(|e| e.to_string())?;
        Ok(list_io_ports(&midi_in))
    }

    pub fn connect(
        port_filter: Option<&str>,
        tx: mpsc::Sender<MidiInputMsg>,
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
                    for ev in parse_midi_input(msg, now) {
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

/// Build a 12-byte Arturia `0x41` parameter write SysEx message for the original DrumBrute.
pub fn build_arturia_sysex_write(param: u8, value: u8) -> [u8; 12] {
    [
        0xF0,
        0x00,
        0x20,
        0x6B,
        0x7F,
        0x42,
        0x02,
        0x00,
        0x41,
        param & 0x7F,
        value & 0x7F,
        0xF7,
    ]
}

/// Validate a whitelisted DrumBrute `0x41` configuration parameter and return its label.
pub fn validate_arturia_param(param: u8, value: u8) -> Result<&'static str, String> {
    match (param, value) {
        (0x2B, 0) => Ok("Roller MIDI Send = Off"),
        (0x2B, 1) => Ok("Roller MIDI Send = On"),
        (0x17, 0) => Ok("HW Seq MIDI Out = Off"),
        (0x17, 1) => Ok("HW Seq MIDI Out = USB & MIDI"),
        (0x17, 2) => Ok("HW Seq MIDI Out = MIDI"),
        (0x17, 3) => Ok("HW Seq MIDI Out = USB"),
        (0x60, 0) => Ok("Transports = Off"),
        (0x60, 1) => Ok("Transports = MMC"),
        (0x60, 2) => Ok("Transports = CC"),
        (0x60, 3) => Ok("Transports = Both"),
        _ => Err(format!(
            "unsupported Arturia DrumBrute param 0x41{param:02x}={value}"
        )),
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

    #[test]
    fn parse_midi_input_decodes_notes_cc_mmc_and_clock() {
        let now = Instant::now();
        assert_eq!(
            parse_midi_input(&[0x99, 36, 110], now),
            vec![MidiInputMsg::NoteOn {
                channel: 9,
                note: 36,
                velocity: 110
            }]
        );
        // NoteOn with velocity 0 is treated as NoteOff and ignored.
        assert!(parse_midi_input(&[0x99, 36, 0], now).is_empty());

        assert_eq!(
            parse_midi_input(&[0xB9, 9, 75], now),
            vec![MidiInputMsg::ControlChange {
                channel: 9,
                controller: 9,
                value: 75
            }]
        );

        assert_eq!(
            parse_midi_input(&[0xF0, 0x7F, 0x7F, 0x06, 0x06, 0xF7], now),
            vec![MidiInputMsg::Mmc(MmcCommand::RecordStart)]
        );
        assert_eq!(
            parse_midi_input(&[0xF0, 0x7F, 0x7F, 0x06, 0x07, 0xF7], now),
            vec![MidiInputMsg::Mmc(MmcCommand::RecordExit)]
        );
        assert_eq!(
            parse_midi_input(&[0xF8], now),
            vec![MidiInputMsg::Clock(MidiClockMsg::Pulse(now))]
        );
    }

    #[test]
    fn arturia_sysex_packet_and_allowlist_work() {
        assert_eq!(
            build_arturia_sysex_write(0x2B, 1),
            [0xF0, 0x00, 0x20, 0x6B, 0x7F, 0x42, 0x02, 0x00, 0x41, 0x2B, 0x01, 0xF7]
        );
        assert_eq!(
            validate_arturia_param(0x2B, 1),
            Ok("Roller MIDI Send = On")
        );
        assert_eq!(
            validate_arturia_param(0x17, 0),
            Ok("HW Seq MIDI Out = Off")
        );
        assert_eq!(
            validate_arturia_param(0x60, 3),
            Ok("Transports = Both")
        );
        assert!(validate_arturia_param(0x2B, 2).is_err());
        assert!(validate_arturia_param(0x99, 0).is_err());
    }
}
