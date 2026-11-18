use midir::{MidiOutput, MidiOutputConnection};
use std::sync::{Arc, Mutex};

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

/// Real hardware USB-MIDI / DIN-MIDI output using `midir`.
pub struct MidirSink {
    conn: Mutex<MidiOutputConnection>,
    name: String,
}

impl MidirSink {
    pub fn list_ports() -> Result<Vec<String>, String> {
        let midi_out = MidiOutput::new("drumbrute-mcp-list").map_err(|e| e.to_string())?;
        let ports = midi_out.ports();
        Ok(ports
            .iter()
            .filter_map(|p| midi_out.port_name(p).ok())
            .collect())
    }

    pub fn connect(port_filter: Option<&str>) -> Result<Self, String> {
        let midi_out = MidiOutput::new("drumbrute-mcp").map_err(|e| e.to_string())?;
        let ports = midi_out.ports();
        if ports.is_empty() {
            return Err("no MIDI output ports found".into());
        }

        let needle = port_filter.unwrap_or("drumbrute").to_lowercase();
        let chosen = ports
            .iter()
            .find(|p| {
                midi_out
                    .port_name(p)
                    .map(|n| n.to_lowercase().contains(&needle))
                    .unwrap_or(false)
            })
            .or_else(|| {
                if port_filter.is_none() {
                    ports.first()
                } else {
                    None
                }
            })
            .ok_or_else(|| {
                let avail: Vec<String> = ports
                    .iter()
                    .filter_map(|p| midi_out.port_name(p).ok())
                    .collect();
                format!(
                    "no MIDI port matching '{}'; available: {:?}",
                    port_filter.unwrap_or("drumbrute"),
                    avail
                )
            })?;

        let name = midi_out
            .port_name(chosen)
            .unwrap_or_else(|_| "unknown".into());
        let conn = midi_out
            .connect(chosen, "drumbrute-out")
            .map_err(|e| format!("failed to connect to MIDI port '{name}': {e}"))?;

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
