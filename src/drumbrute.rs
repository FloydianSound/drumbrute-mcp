use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub const DEFAULT_MIDI_CHANNEL: u8 = 9; // MIDI Channel 10 (0-indexed)

/// All 17 analog voices on the original Arturia DrumBrute (factory MIDI map).
pub const VOICES: &[(&str, u8)] = &[
    ("kick1", 36),
    ("kick2", 37),
    ("snare", 38),
    ("clap", 39),
    ("rim", 40),
    ("claves", 41),
    ("hat_closed", 42),
    ("hat_open", 43),
    ("conga_high", 44),
    ("tom_high", 45),
    ("conga_low", 46),
    ("tom_low", 47),
    ("cymbal", 48),
    ("rev_cymbal", 49),
    ("maracas", 50),
    ("tambourine", 51),
    ("zap", 52),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrumMap {
    pub channel: u8,
    pub notes: BTreeMap<String, u8>,
}

impl Default for DrumMap {
    fn default() -> Self {
        let mut notes = BTreeMap::new();
        for &(name, note) in VOICES {
            notes.insert(name.to_string(), note);
        }
        Self {
            channel: DEFAULT_MIDI_CHANNEL,
            notes,
        }
    }
}

impl DrumMap {
    pub fn note_for(&self, voice: &str) -> Option<u8> {
        self.notes.get(voice).copied()
    }

    pub fn voice_for_note(&self, channel: u8, note: u8) -> Option<&str> {
        if channel != self.channel {
            return None;
        }
        self.notes
            .iter()
            .find(|(_, n)| **n == note)
            .map(|(voice, _)| voice.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TransitionMode {
    Immediate,
    #[default]
    NextBar,
    #[serde(rename = "fill_1bar")]
    Fill1Bar,
    #[serde(rename = "morph_4bars")]
    Morph4Bars,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PatternMode {
    #[default]
    Replace,
    Layer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pattern {
    pub name: String,
    pub steps: usize,
    /// Map of voice name -> step velocities (0 = rest, 1..=127 = hit).
    pub tracks: BTreeMap<String, Vec<u8>>,
}

impl Default for Pattern {
    fn default() -> Self {
        let mut raw = BTreeMap::new();
        raw.insert("kick1".into(), "X...X...X...X...".into());
        raw.insert("snare".into(), "....X.......X...".into());
        raw.insert("hat_closed".into(), "x.o.x.o.x.o.x.o.".into());
        raw.insert("hat_open".into(), "..o.......o.....".into());
        Self::from_notation("init_house", &raw, None).expect("default pattern valid")
    }
}

impl Pattern {
    /// Parse compact drum-tab strings (`X`=120, `x`=90, `o`=45, `.`/`-`/`_`=0).
    pub fn from_notation(
        name: impl Into<String>,
        voices: &BTreeMap<String, String>,
        explicit_steps: Option<usize>,
    ) -> Result<Self, String> {
        let inferred_steps = voices
            .values()
            .map(|s| s.chars().filter(|c| !c.is_whitespace()).count())
            .max()
            .unwrap_or(16)
            .max(1);

        let steps = explicit_steps.unwrap_or(inferred_steps);
        if !matches!(steps, 16 | 32 | 64) && explicit_steps.is_some() {
            return Err(format!("steps must be 16, 32, or 64 (got {steps})"));
        }
        let steps = if steps <= 16 {
            16
        } else if steps <= 32 {
            32
        } else {
            64
        };

        let mut tracks = BTreeMap::new();
        for (voice, notation) in voices {
            let parsed = parse_step_string(notation, steps)?;
            if parsed.iter().any(|&v| v > 0) {
                tracks.insert(voice.clone(), parsed);
            }
        }

        Ok(Self {
            name: name.into(),
            steps,
            tracks,
        })
    }

    /// Render pattern back into compact `X/x/o/.` notation for LLM context.
    pub fn to_notation(&self) -> BTreeMap<String, String> {
        self.tracks
            .iter()
            .map(|(voice, vels)| {
                let s: String = vels
                    .iter()
                    .map(|&v| match v {
                        0 => '.',
                        1..=65 => 'o',
                        66..=105 => 'x',
                        _ => 'X',
                    })
                    .collect();
                (voice.clone(), s)
            })
            .collect()
    }

    /// Merge another pattern's voices on top of `self` (for `PatternMode::Layer`).
    pub fn layered_with(&self, overlay: &Pattern) -> Pattern {
        let steps = self.steps.max(overlay.steps);
        let mut tracks = BTreeMap::new();
        for (k, v) in &self.tracks {
            tracks.insert(k.clone(), tile_steps(v, steps));
        }
        for (k, v) in &overlay.tracks {
            tracks.insert(k.clone(), tile_steps(v, steps));
        }
        Pattern {
            name: overlay.name.clone(),
            steps,
            tracks,
        }
    }

    /// Record or overdub a single live hit at `step_index` (clamped 1..=127).
    pub fn record_hit(&mut self, voice: &str, step_index: usize, velocity: u8) {
        let idx = step_index % self.steps.max(1);
        let vel = velocity.clamp(1, 127);
        let track = self
            .tracks
            .entry(voice.to_string())
            .or_insert_with(|| vec![0; self.steps]);
        track[idx] = vel;
    }

    /// Toggle a step on/off (rest <-> normal hit) for interactive UI step editing.
    pub fn toggle_step(&mut self, voice: &str, step_index: usize) {
        let idx = step_index % self.steps.max(1);
        let track = self
            .tracks
            .entry(voice.to_string())
            .or_insert_with(|| vec![0; self.steps]);
        track[idx] = if track[idx] > 0 { 0 } else { 90 };
    }

    /// Return the hits `(voice, velocity)` at `step_index` (wrapped modulo `self.steps`).
    pub fn hits_at(&self, step_index: usize, muted: &HashSet<String>) -> Vec<(&str, u8)> {
        let idx = step_index % self.steps;
        let mut out = Vec::new();
        for (voice, vels) in &self.tracks {
            if muted.contains(voice) {
                continue;
            }
            let vel = vels[idx];
            if vel > 0 {
                out.push((voice.as_str(), vel));
            }
        }
        out
    }

    /// Build a 1-bar turnaround fill pattern derived from `target` (snare/clap/tom build).
    pub fn build_turnaround_fill(&self, target: &Pattern) -> Pattern {
        let mut fill = self.clone();
        fill.name = format!("{}_fill", self.name);
        let steps = fill.steps;
        // Keep kick on beat 1 only, clear other kicks for tension, and add a snare/tom roll at the end of the bar.
        if let Some(kick) = fill.tracks.get_mut("kick1") {
            for (i, v) in kick.iter_mut().enumerate() {
                if i % 16 >= 8 {
                    *v = 0;
                }
            }
        }
        let mut snare_roll = vec![0u8; steps];
        let mut tom_roll = vec![0u8; steps];
        let bar_start = steps.saturating_sub(16);
        for i in bar_start..steps {
            let offset = i - bar_start;
            match offset {
                4 => snare_roll[i] = 90,
                8 | 10 => snare_roll[i] = 85,
                12 | 13 => tom_roll[i] = 95,
                14 | 15 => snare_roll[i] = 120,
                _ => {}
            }
        }
        fill.tracks.insert("snare".into(), snare_roll);
        fill.tracks.insert("tom_high".into(), tom_roll);
        if let Some(clap) = target.tracks.get("clap") {
            fill.tracks.insert("clap".into(), tile_steps(clap, steps));
        }
        fill
    }

    /// Build a 4-bar progressive morph stage (stage 0..=2) from `self` toward `target`.
    pub fn morph_stage(&self, target: &Pattern, stage: u8) -> Pattern {
        let steps = self.steps.max(target.steps);
        let mut tracks = BTreeMap::new();
        for (k, v) in &self.tracks {
            tracks.insert(k.clone(), tile_steps(v, steps));
        }

        let high_perc = ["hat_closed", "hat_open", "maracas", "tambourine", "cymbal", "rev_cymbal", "claves"];
        let mid_perc = ["snare", "clap", "rim", "tom_low", "tom_high", "conga_low", "conga_high", "zap"];

        let apply_group = |tracks: &mut BTreeMap<String, Vec<u8>>, group: &[&str]| {
            for &voice in group {
                if let Some(tv) = target.tracks.get(voice) {
                    tracks.insert(voice.to_string(), tile_steps(tv, steps));
                } else {
                    tracks.remove(voice);
                }
            }
        };

        if stage >= 1 {
            apply_group(&mut tracks, &high_perc);
        }
        if stage >= 2 {
            apply_group(&mut tracks, &mid_perc);
        }

        Pattern {
            name: format!("{}_morph_{}", target.name, stage),
            steps,
            tracks,
        }
    }
}

fn parse_step_string(s: &str, target_steps: usize) -> Result<Vec<u8>, String> {
    let chars: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    if chars.is_empty() {
        return Ok(vec![0; target_steps]);
    }
    let mut parsed = Vec::with_capacity(chars.len());
    for ch in chars {
        let vel = match ch {
            'X' | 'A' => 120,
            'x' | '1' => 90,
            'o' | 'g' => 45,
            '.' | '-' | '_' | '0' => 0,
            other => {
                return Err(format!(
                    "invalid step character '{other}' (use X, x, o, or .)"
                ));
            }
        };
        parsed.push(vel);
    }
    Ok(tile_steps(&parsed, target_steps))
}

fn tile_steps(src: &[u8], target_steps: usize) -> Vec<u8> {
    if src.is_empty() {
        return vec![0; target_steps];
    }
    (0..target_steps).map(|i| src[i % src.len()]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_tiles_16_to_32_steps() {
        let mut voices = BTreeMap::new();
        voices.insert("kick1".into(), "X...x...o.......".into());
        let p = Pattern::from_notation("test", &voices, Some(32)).unwrap();
        assert_eq!(p.steps, 32);
        assert_eq!(p.tracks["kick1"][0], 120);
        assert_eq!(p.tracks["kick1"][4], 90);
        assert_eq!(p.tracks["kick1"][8], 45);
        assert_eq!(p.tracks["kick1"][16], 120);
    }

    #[test]
    fn rejects_invalid_step_chars() {
        let mut voices = BTreeMap::new();
        voices.insert("snare".into(), "X..?".into());
        assert!(Pattern::from_notation("bad", &voices, None).is_err());
    }

    #[test]
    fn morph_stages_progress_voices() {
        let current = Pattern::default();
        let mut v = BTreeMap::new();
        v.insert("kick1".into(), "X..x..X...x.....".into());
        v.insert("hat_closed".into(), "xxxxxxxxxxxxxxxx".into());
        v.insert("clap".into(), "....X.......X...".into());
        let target = Pattern::from_notation("techno", &v, None).unwrap();

        let s1 = current.morph_stage(&target, 1);
        assert_eq!(s1.tracks["hat_closed"], target.tracks["hat_closed"]);
        assert_eq!(s1.tracks["kick1"], current.tracks["kick1"]);

        let s2 = current.morph_stage(&target, 2);
        assert_eq!(s2.tracks["clap"], target.tracks["clap"]);
        assert_eq!(s2.tracks["kick1"], current.tracks["kick1"]);
    }

    #[test]
    fn voice_lookup_and_record_hit_work() {
        let map = DrumMap::default();
        assert_eq!(map.voice_for_note(DEFAULT_MIDI_CHANNEL, 36), Some("kick1"));
        assert_eq!(map.voice_for_note(DEFAULT_MIDI_CHANNEL, 52), Some("zap"));
        assert_eq!(map.voice_for_note(0, 36), None);
        assert_eq!(map.voice_for_note(DEFAULT_MIDI_CHANNEL, 99), None);

        let mut pat = Pattern::default();
        pat.record_hit("clap", 4, 120);
        assert_eq!(pat.tracks["clap"][4], 120);
        assert_eq!(pat.to_notation()["clap"].chars().nth(4), Some('X'));
    }
}
