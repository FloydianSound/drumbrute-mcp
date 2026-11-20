use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ARTURIA_PAGE: u8 = 0x41;

/// Universal MIDI Device Inquiry (`F0 7E 7F 06 01 F7`).
pub const DEVICE_INQUIRY: [u8; 6] = [0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7];

#[derive(Debug, Clone, Copy)]
pub enum ParamKind {
    Enum(&'static [(u8, &'static str)]),
    Range {
        min: u8,
        max: u8,
        unit: &'static str,
    },
    MidiChannel,
    UserOrMidiChannel,
    MidiNote {
        voice: &'static str,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct ParamSpec {
    pub param: u8,
    pub section: &'static str,
    pub name: &'static str,
    pub kind: ParamKind,
}

const OFF_ON: &[(u8, &str)] = &[(0, "Off"), (1, "On")];
const MIDI_PORT_ROUTE: &[(u8, &str)] = &[
    (0, "Off"),
    (1, "USB & MIDI"),
    (2, "USB"),
    (3, "MIDI"),
];
const CLOCK_IO: &[(u8, &str)] = &[
    (0, "1step"),
    (1, "2pulse (Korg)"),
    (2, "24PPQ"),
    (3, "48PPQ"),
];
const TAP_TEMPO: &[(u8, &str)] = &[(2, "2 taps"), (3, "3 taps"), (4, "4 taps")];
const METRONOME_DIV: &[(u8, &str)] = &[
    (0, "1/4"),
    (1, "1/4T"),
    (2, "1/8"),
    (3, "1/8T"),
    (4, "1/16"),
    (5, "1/16T"),
    (6, "1/32"),
];
const PAUSE_MODE: &[(u8, &str)] = &[(0, "From current"), (1, "From beginning")];
const NEXT_BANK: &[(u8, &str)] = &[(0, "Then pattern"), (1, "Switches instantly")];
const ROLLER_MODE: &[(u8, &str)] = &[(0, "Looper"), (1, "Roller")];
const TRANSPORT_MODE: &[(u8, &str)] = &[
    (0, "Off"),
    (1, "MIDI"),
    (2, "MMC"),
    (3, "Both"),
];

/// Complete 43-register `0x41` Arturia SysEx parameter table for Original DrumBrute (v1.2.1.0).
pub const ALL_PARAMS: &[ParamSpec] = &[
    // Controller (5)
    ParamSpec {
        param: 0x06,
        section: "Controller",
        name: "Keyboard Channel",
        kind: ParamKind::MidiChannel,
    },
    ParamSpec {
        param: 0x50,
        section: "Controller",
        name: "Vegas Mode",
        kind: ParamKind::Enum(OFF_ON),
    },
    ParamSpec {
        param: 0x01,
        section: "Controller",
        name: "Local Control",
        kind: ParamKind::Enum(OFF_ON),
    },
    ParamSpec {
        param: 0x21,
        section: "Controller",
        name: "Pads Send MIDI Notes",
        kind: ParamKind::Enum(MIDI_PORT_ROUTE),
    },
    ParamSpec {
        param: 0x17,
        section: "Controller",
        name: "Sequencer Sends MIDI Notes",
        kind: ParamKind::Enum(MIDI_PORT_ROUTE),
    },
    // Global (11)
    ParamSpec {
        param: 0x10,
        section: "Global",
        name: "Clock In/Out Settings",
        kind: ParamKind::Enum(CLOCK_IO),
    },
    ParamSpec {
        param: 0x11,
        section: "Global",
        name: "Auto-sync",
        kind: ParamKind::Enum(OFF_ON),
    },
    ParamSpec {
        param: 0x12,
        section: "Global",
        name: "Tap Tempo",
        kind: ParamKind::Enum(TAP_TEMPO),
    },
    ParamSpec {
        param: 0x13,
        section: "Global",
        name: "Global BPM",
        kind: ParamKind::Enum(OFF_ON),
    },
    ParamSpec {
        param: 0x16,
        section: "Global",
        name: "Wait to Load Pattern",
        kind: ParamKind::Enum(OFF_ON),
    },
    ParamSpec {
        param: 0x20,
        section: "Global",
        name: "Accent Velocity Threshold",
        kind: ParamKind::Range {
            min: 1,
            max: 127,
            unit: "",
        },
    },
    ParamSpec {
        param: 0x22,
        section: "Global",
        name: "Metronome",
        kind: ParamKind::Enum(METRONOME_DIV),
    },
    ParamSpec {
        param: 0x51,
        section: "Global",
        name: "Step Repeat Randomizer",
        kind: ParamKind::Enum(OFF_ON),
    },
    ParamSpec {
        param: 0x52,
        section: "Global",
        name: "Step Repeat Probability",
        kind: ParamKind::Range {
            min: 0,
            max: 100,
            unit: "%",
        },
    },
    ParamSpec {
        param: 0x23,
        section: "Global",
        name: "Pause Mode",
        kind: ParamKind::Enum(PAUSE_MODE),
    },
    ParamSpec {
        param: 0x24,
        section: "Global",
        name: "Next Bank",
        kind: ParamKind::Enum(NEXT_BANK),
    },
    // Roller (3)
    ParamSpec {
        param: 0x53,
        section: "Roller",
        name: "Roller Mode",
        kind: ParamKind::Enum(ROLLER_MODE),
    },
    ParamSpec {
        param: 0x2B,
        section: "Roller",
        name: "Roller MIDI Send",
        kind: ParamKind::Enum(OFF_ON),
    },
    ParamSpec {
        param: 0x25,
        section: "Roller",
        name: "Roller CC",
        kind: ParamKind::Range {
            min: 0,
            max: 127,
            unit: "CC",
        },
    },
    // Transport (7)
    ParamSpec {
        param: 0x60,
        section: "Transport",
        name: "Transports",
        kind: ParamKind::Enum(TRANSPORT_MODE),
    },
    ParamSpec {
        param: 0x61,
        section: "Transport",
        name: "Stop Channel",
        kind: ParamKind::UserOrMidiChannel,
    },
    ParamSpec {
        param: 0x64,
        section: "Transport",
        name: "Stop CC",
        kind: ParamKind::Range {
            min: 0,
            max: 127,
            unit: "CC",
        },
    },
    ParamSpec {
        param: 0x62,
        section: "Transport",
        name: "Rec Channel",
        kind: ParamKind::UserOrMidiChannel,
    },
    ParamSpec {
        param: 0x65,
        section: "Transport",
        name: "Rec CC",
        kind: ParamKind::Range {
            min: 0,
            max: 127,
            unit: "CC",
        },
    },
    ParamSpec {
        param: 0x63,
        section: "Transport",
        name: "Play Channel",
        kind: ParamKind::UserOrMidiChannel,
    },
    ParamSpec {
        param: 0x66,
        section: "Transport",
        name: "Play CC",
        kind: ParamKind::Range {
            min: 0,
            max: 127,
            unit: "CC",
        },
    },
    // Drum Map (17 voices, 0x30..=0x40)
    ParamSpec { param: 0x30, section: "Drum Map", name: "Kick 1 Note", kind: ParamKind::MidiNote { voice: "kick1" } },
    ParamSpec { param: 0x31, section: "Drum Map", name: "Kick 2 Note", kind: ParamKind::MidiNote { voice: "kick2" } },
    ParamSpec { param: 0x32, section: "Drum Map", name: "Snare Note", kind: ParamKind::MidiNote { voice: "snare" } },
    ParamSpec { param: 0x33, section: "Drum Map", name: "Clap Note", kind: ParamKind::MidiNote { voice: "clap" } },
    ParamSpec { param: 0x34, section: "Drum Map", name: "Rim Note", kind: ParamKind::MidiNote { voice: "rim" } },
    ParamSpec { param: 0x35, section: "Drum Map", name: "Claves Note", kind: ParamKind::MidiNote { voice: "claves" } },
    ParamSpec { param: 0x36, section: "Drum Map", name: "Closed Hat Note", kind: ParamKind::MidiNote { voice: "hat_closed" } },
    ParamSpec { param: 0x37, section: "Drum Map", name: "Open Hat Note", kind: ParamKind::MidiNote { voice: "hat_open" } },
    ParamSpec { param: 0x38, section: "Drum Map", name: "Conga H Note", kind: ParamKind::MidiNote { voice: "conga_high" } },
    ParamSpec { param: 0x39, section: "Drum Map", name: "Tom H Note", kind: ParamKind::MidiNote { voice: "tom_high" } },
    ParamSpec { param: 0x3A, section: "Drum Map", name: "Conga L Note", kind: ParamKind::MidiNote { voice: "conga_low" } },
    ParamSpec { param: 0x3B, section: "Drum Map", name: "Tom L Note", kind: ParamKind::MidiNote { voice: "tom_low" } },
    ParamSpec { param: 0x3C, section: "Drum Map", name: "Cymbal Note", kind: ParamKind::MidiNote { voice: "cymbal" } },
    ParamSpec { param: 0x3D, section: "Drum Map", name: "Rev Cymb Note", kind: ParamKind::MidiNote { voice: "rev_cymbal" } },
    ParamSpec { param: 0x3E, section: "Drum Map", name: "Maracas Note", kind: ParamKind::MidiNote { voice: "maracas" } },
    ParamSpec { param: 0x3F, section: "Drum Map", name: "Tambourine Note", kind: ParamKind::MidiNote { voice: "tambourine" } },
    ParamSpec { param: 0x40, section: "Drum Map", name: "Zap Note", kind: ParamKind::MidiNote { voice: "zap" } },
];

/// Build an 11-byte Arturia `0x41` parameter read request.
pub fn build_read(param: u8) -> [u8; 11] {
    [
        0xF0,
        0x00,
        0x20,
        0x6B,
        0x7F,
        0x42,
        0x01,
        0x00,
        ARTURIA_PAGE,
        param & 0x7F,
        0xF7,
    ]
}

/// Build a 12-byte Arturia `0x41` parameter write command.
pub fn build_write(param: u8, value: u8) -> [u8; 12] {
    [
        0xF0,
        0x00,
        0x20,
        0x6B,
        0x7F,
        0x42,
        0x02,
        0x00,
        ARTURIA_PAGE,
        param & 0x7F,
        value & 0x7F,
        0xF7,
    ]
}

pub fn find_param(param: u8) -> Option<&'static ParamSpec> {
    ALL_PARAMS.iter().find(|spec| spec.param == param)
}

pub fn voice_for_drum_map_param(param: u8) -> Option<&'static str> {
    match find_param(param)?.kind {
        ParamKind::MidiNote { voice } => Some(voice),
        _ => None,
    }
}

/// Validate a DrumBrute `0x41` parameter write against the 43-register schema.
pub fn validate_param(param: u8, value: u8) -> Result<String, String> {
    let Some(spec) = find_param(param) else {
        return Err(format!(
            "unsupported Arturia DrumBrute param 0x41{param:02x}={value}"
        ));
    };

    let formatted = match spec.kind {
        ParamKind::Enum(choices) => {
            let Some((_, label)) = choices.iter().find(|&&(v, _)| v == value) else {
                return Err(format!(
                    "invalid value {value} for {} (0x41{param:02x})",
                    spec.name
                ));
            };
            (*label).to_string()
        }
        ParamKind::Range { min, max, unit } => {
            if value < min || value > max {
                return Err(format!(
                    "value {value} out of range {min}..={max} for {} (0x41{param:02x})",
                    spec.name
                ));
            }
            if unit.is_empty() {
                format!("{value}")
            } else if unit == "%" {
                format!("{value}%")
            } else {
                format!("{unit} {value}")
            }
        }
        ParamKind::MidiChannel => {
            if value > 15 {
                return Err(format!(
                    "channel value {value} out of range 0..=15 for {}",
                    spec.name
                ));
            }
            format!("Ch {}", value + 1)
        }
        ParamKind::UserOrMidiChannel => {
            if value == 0x41 {
                "User".to_string()
            } else if value <= 15 {
                format!("Ch {}", value + 1)
            } else {
                return Err(format!(
                    "channel value {value} must be 0..=15 or 0x41 (User) for {}",
                    spec.name
                ));
            }
        }
        ParamKind::MidiNote { .. } => {
            if value > 127 {
                return Err(format!("MIDI note {value} out of range 0..=127"));
            }
            format!("#{value}")
        }
    };

    Ok(format!("{} = {formatted}", spec.name))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HardwareConfig {
    pub firmware: Option<String>,
    /// Map of `0x41` param byte -> last read/written value.
    pub values: BTreeMap<u8, u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ParamChoiceDto {
    pub value: u8,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ParamSpecDto {
    pub param: u8,
    pub hex: String,
    pub section: &'static str,
    pub name: &'static str,
    pub kind: &'static str,
    pub min: Option<u8>,
    pub max: Option<u8>,
    pub unit: Option<&'static str>,
    pub voice: Option<&'static str>,
    pub choices: Vec<ParamChoiceDto>,
}

pub fn specs_dto() -> Vec<ParamSpecDto> {
    ALL_PARAMS
        .iter()
        .map(|s| match s.kind {
            ParamKind::Enum(choices) => ParamSpecDto {
                param: s.param,
                hex: format!("0x41{:02x}", s.param),
                section: s.section,
                name: s.name,
                kind: "enum",
                min: None,
                max: None,
                unit: None,
                voice: None,
                choices: choices
                    .iter()
                    .map(|&(v, l)| ParamChoiceDto {
                        value: v,
                        label: l.to_string(),
                    })
                    .collect(),
            },
            ParamKind::Range { min, max, unit } => ParamSpecDto {
                param: s.param,
                hex: format!("0x41{:02x}", s.param),
                section: s.section,
                name: s.name,
                kind: "range",
                min: Some(min),
                max: Some(max),
                unit: (!unit.is_empty()).then_some(unit),
                voice: None,
                choices: Vec::new(),
            },
            ParamKind::MidiChannel => ParamSpecDto {
                param: s.param,
                hex: format!("0x41{:02x}", s.param),
                section: s.section,
                name: s.name,
                kind: "enum",
                min: None,
                max: None,
                unit: None,
                voice: None,
                choices: (0u8..=15)
                    .map(|ch| ParamChoiceDto {
                        value: ch,
                        label: format!("Ch {}", ch + 1),
                    })
                    .collect(),
            },
            ParamKind::UserOrMidiChannel => {
                let mut choices: Vec<ParamChoiceDto> = (0u8..=15)
                    .map(|ch| ParamChoiceDto {
                        value: ch,
                        label: format!("Ch {}", ch + 1),
                    })
                    .collect();
                choices.push(ParamChoiceDto {
                    value: 0x41,
                    label: "User".to_string(),
                });
                ParamSpecDto {
                    param: s.param,
                    hex: format!("0x41{:02x}", s.param),
                    section: s.section,
                    name: s.name,
                    kind: "enum",
                    min: None,
                    max: None,
                    unit: None,
                    voice: None,
                    choices,
                }
            }
            ParamKind::MidiNote { voice } => ParamSpecDto {
                param: s.param,
                hex: format!("0x41{:02x}", s.param),
                section: s.section,
                name: s.name,
                kind: "note",
                min: Some(0),
                max: Some(127),
                unit: None,
                voice: Some(voice),
                choices: Vec::new(),
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_has_all_43_unique_params() {
        assert_eq!(ALL_PARAMS.len(), 43);
        let mut seen = std::collections::HashSet::new();
        for spec in ALL_PARAMS {
            assert!(seen.insert(spec.param), "duplicate param 0x{:02x}", spec.param);
        }
        assert_eq!(voice_for_drum_map_param(0x30), Some("kick1"));
        assert_eq!(voice_for_drum_map_param(0x40), Some("zap"));
        assert_eq!(voice_for_drum_map_param(0x2B), None);
    }

    #[test]
    fn read_write_packets_and_validation_match_sysex_controls() {
        assert_eq!(
            build_read(0x2B),
            [0xF0, 0x00, 0x20, 0x6B, 0x7F, 0x42, 0x01, 0x00, 0x41, 0x2B, 0xF7]
        );
        assert_eq!(
            build_write(0x2B, 1),
            [0xF0, 0x00, 0x20, 0x6B, 0x7F, 0x42, 0x02, 0x00, 0x41, 0x2B, 0x01, 0xF7]
        );
        // Verify corrected 0x17 and 0x60 labels matching sysex-controls UI files.
        assert_eq!(validate_param(0x17, 2).unwrap(), "Sequencer Sends MIDI Notes = USB");
        assert_eq!(validate_param(0x17, 3).unwrap(), "Sequencer Sends MIDI Notes = MIDI");
        assert_eq!(validate_param(0x60, 1).unwrap(), "Transports = MIDI");
        assert_eq!(validate_param(0x60, 2).unwrap(), "Transports = MMC");
        assert_eq!(validate_param(0x61, 0x41).unwrap(), "Stop Channel = User");
        assert_eq!(validate_param(0x20, 110).unwrap(), "Accent Velocity Threshold = 110");
        assert!(validate_param(0x20, 0).is_err());
        assert!(validate_param(0x52, 101).is_err());
        assert!(validate_param(0x99, 0).is_err());
    }
}
