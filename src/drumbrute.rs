use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TimeDivision {
    Eighth,
    EighthTriplet,
    #[default]
    Sixteenth,
    SixteenthTriplet,
    ThirtySecond,
}

impl TimeDivision {
    pub fn pulses_per_step(self) -> u8 {
        match self {
            Self::Eighth => 12,
            Self::EighthTriplet => 8,
            Self::Sixteenth => 6,
            Self::SixteenthTriplet => 4,
            Self::ThirtySecond => 3,
        }
    }

    pub fn steps_per_beat(self) -> u8 {
        match self {
            Self::Eighth => 2,
            Self::EighthTriplet => 3,
            Self::Sixteenth => 4,
            Self::SixteenthTriplet => 6,
            Self::ThirtySecond => 8,
        }
    }
}

fn default_swing() -> u8 {
    50
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pattern {
    pub name: String,
    pub steps: usize,
    /// Map of voice name -> step velocities (0 = rest, 1..=127 = hit).
    pub tracks: BTreeMap<String, Vec<u8>>,
    #[serde(default)]
    pub time_division: TimeDivision,
    #[serde(default = "default_swing")]
    pub swing: u8,
    #[serde(default)]
    pub randomness: u8,
    #[serde(default)]
    pub polyrhythm: bool,
    #[serde(default)]
    pub voice_lengths: BTreeMap<String, usize>,
    #[serde(default)]
    pub voice_swing: BTreeMap<String, u8>,
    #[serde(default)]
    pub voice_randomness: BTreeMap<String, u8>,
    #[serde(default)]
    pub patch_sheet: BTreeMap<String, f32>,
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
        if !matches!(steps, 16 | 32 | 48 | 64) && explicit_steps.is_some() {
            return Err(format!("steps must be 16, 32, 48, or 64 (got {steps})"));
        }
        let steps = if steps <= 16 {
            16
        } else if steps <= 32 {
            32
        } else if steps <= 48 {
            48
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
            time_division: TimeDivision::default(),
            swing: default_swing(),
            randomness: 0,
            polyrhythm: false,
            voice_lengths: BTreeMap::new(),
            voice_swing: BTreeMap::new(),
            voice_randomness: BTreeMap::new(),
            patch_sheet: BTreeMap::new(),
        })
    }

    fn with_meta_from(mut self, src: &Pattern) -> Self {
        self.time_division = src.time_division;
        self.swing = src.swing;
        self.randomness = src.randomness;
        self.polyrhythm = src.polyrhythm;
        self.voice_lengths = src.voice_lengths.clone();
        self.voice_swing = src.voice_swing.clone();
        self.voice_randomness = src.voice_randomness.clone();
        self.patch_sheet = src.patch_sheet.clone();
        self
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
            time_division: TimeDivision::default(),
            swing: default_swing(),
            randomness: 0,
            polyrhythm: false,
            voice_lengths: BTreeMap::new(),
            voice_swing: BTreeMap::new(),
            voice_randomness: BTreeMap::new(),
            patch_sheet: BTreeMap::new(),
        }
        .with_meta_from(self)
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

    /// Cycle a step through 0 (.) -> 90 (x) -> 120 (X) -> 45 (o) -> 0 (.).
    pub fn cycle_step(&mut self, voice: &str, step_index: usize) -> u8 {
        let steps = self.steps.max(1);
        let idx = step_index % steps;
        let next = {
            let track = self
                .tracks
                .entry(voice.to_string())
                .or_insert_with(|| vec![0; steps]);
            let v = match track[idx] {
                0 => 90,
                1..=65 => 0,
                66..=105 => 120,
                106.. => 45,
            };
            track[idx] = v;
            v
        };
        if next == 0
            && self
                .tracks
                .get(voice)
                .is_some_and(|t| t.iter().all(|&v| v == 0))
        {
            self.tracks.remove(voice);
        }
        next
    }

    /// Remove all hits across every voice while preserving step length.
    pub fn clear(&mut self) {
        self.tracks.clear();
        self.name = "cleared".into();
    }

    /// Resize step count to 16, 32, 48, or 64, tiling or truncating existing tracks.
    pub fn resize_steps(&mut self, new_steps: usize) -> Result<(), String> {
        if !matches!(new_steps, 16 | 32 | 48 | 64) {
            return Err(format!(
                "steps must be 16, 32, 48, or 64 (got {new_steps})"
            ));
        }
        for vels in self.tracks.values_mut() {
            *vels = tile_steps(vels, new_steps);
        }
        for len in self.voice_lengths.values_mut() {
            *len = (*len).clamp(1, new_steps);
        }
        self.steps = new_steps;
        Ok(())
    }

    /// Remove all hits for a single voice without clearing the rest of the pattern.
    pub fn clear_voice(&mut self, voice: &str) -> bool {
        self.tracks.remove(voice).is_some()
    }

    /// Set a step's velocity (`0..=127`), pruning the voice track if every step is zero.
    pub fn set_step_velocity(&mut self, voice: &str, step_index: usize, velocity: u8) {
        let steps = self.steps.max(1);
        let idx = step_index % steps;
        let vel = velocity.min(127);
        if vel == 0 && !self.tracks.contains_key(voice) {
            return;
        }
        let track = self
            .tracks
            .entry(voice.to_string())
            .or_insert_with(|| vec![0; steps]);
        if track.len() != steps {
            *track = tile_steps(track, steps);
        }
        track[idx] = vel;
        if vel == 0 && track.iter().all(|&v| v == 0) {
            self.tracks.remove(voice);
        }
    }

    /// Copy one 16-step bar (`from_bar` in `0..4`) onto `to_bar` (`0..4`), resizing up if needed.
    pub fn copy_bar(&mut self, from_bar: usize, to_bar: usize) -> Result<(), String> {
        if from_bar >= 4 || to_bar >= 4 {
            return Err(format!("bar index must be 0..=3 (got {from_bar} -> {to_bar})"));
        }
        if from_bar * 16 >= self.steps {
            return Err(format!(
                "source bar {} exceeds current pattern length ({} steps)",
                from_bar + 1,
                self.steps
            ));
        }
        let needed_steps = (to_bar + 1) * 16;
        if needed_steps > self.steps {
            self.resize_steps(needed_steps)?;
        }
        let src_start = from_bar * 16;
        let dst_start = to_bar * 16;
        if src_start != dst_start {
            for vels in self.tracks.values_mut() {
                vels.copy_within(src_start..src_start + 16, dst_start);
            }
        }
        Ok(())
    }

    pub fn effective_voice_length(&self, voice: &str) -> usize {
        let max_len = self.steps.max(1);
        if self.polyrhythm {
            self.voice_lengths
                .get(voice)
                .copied()
                .unwrap_or(max_len)
                .clamp(1, max_len)
        } else {
            max_len
        }
    }

    pub fn set_voice_last_step(&mut self, voice: &str, len: usize) -> Result<(), String> {
        if len == 0 {
            self.voice_lengths.remove(voice);
            return Ok(());
        }
        if len > self.steps {
            return Err(format!(
                "voice last step {len} exceeds pattern length ({})",
                self.steps
            ));
        }
        self.voice_lengths.insert(voice.to_string(), len);
        Ok(())
    }

    pub fn effective_swing(&self, voice: &str) -> u8 {
        self.voice_swing
            .get(voice)
            .copied()
            .unwrap_or(self.swing)
            .clamp(50, 75)
    }

    pub fn effective_randomness(&self, voice: &str) -> u8 {
        self.voice_randomness
            .get(voice)
            .copied()
            .unwrap_or(self.randomness)
            .min(100)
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
            time_division: TimeDivision::default(),
            swing: default_swing(),
            randomness: 0,
            polyrhythm: false,
            voice_lengths: BTreeMap::new(),
            voice_swing: BTreeMap::new(),
            voice_randomness: BTreeMap::new(),
            patch_sheet: BTreeMap::new(),
        }
        .with_meta_from(self)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedPattern {
    pub name: String,
    pub bpm: Option<f64>,
    pub steps: usize,
    pub voices: BTreeMap<String, String>,
    #[serde(default)]
    pub bank: Option<u8>,
    #[serde(default)]
    pub slot: Option<u8>,
    #[serde(default)]
    pub time_division: TimeDivision,
    #[serde(default = "default_swing")]
    pub swing: u8,
    #[serde(default)]
    pub randomness: u8,
    #[serde(default)]
    pub polyrhythm: bool,
    #[serde(default)]
    pub voice_lengths: BTreeMap<String, usize>,
    #[serde(default)]
    pub voice_swing: BTreeMap<String, u8>,
    #[serde(default)]
    pub voice_randomness: BTreeMap<String, u8>,
    #[serde(default)]
    pub patch_sheet: BTreeMap<String, f32>,
}

impl SavedPattern {
    pub fn from_pattern(name: impl Into<String>, pat: &Pattern, bpm: Option<f64>) -> Self {
        Self {
            name: name.into(),
            bpm,
            steps: pat.steps,
            voices: pat.to_notation(),
            bank: None,
            slot: None,
            time_division: pat.time_division,
            swing: pat.swing.clamp(50, 75),
            randomness: pat.randomness.min(100),
            polyrhythm: pat.polyrhythm,
            voice_lengths: pat.voice_lengths.clone(),
            voice_swing: pat.voice_swing.clone(),
            voice_randomness: pat.voice_randomness.clone(),
            patch_sheet: pat.patch_sheet.clone(),
        }
    }

    pub fn to_pattern(&self) -> Result<Pattern, String> {
        let mut pat = Pattern::from_notation(&self.name, &self.voices, Some(self.steps))?;
        pat.time_division = self.time_division;
        pat.swing = self.swing.clamp(50, 75);
        pat.randomness = self.randomness.min(100);
        pat.polyrhythm = self.polyrhythm;
        pat.voice_lengths = self
            .voice_lengths
            .iter()
            .map(|(k, &v)| (k.clone(), v.clamp(1, pat.steps)))
            .collect();
        pat.voice_swing = self
            .voice_swing
            .iter()
            .map(|(k, &v)| (k.clone(), v.clamp(50, 75)))
            .collect();
        pat.voice_randomness = self
            .voice_randomness
            .iter()
            .map(|(k, &v)| (k.clone(), v.min(100)))
            .collect();
        pat.patch_sheet = self.patch_sheet.clone();
        Ok(pat)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SongStep {
    pub pattern: String,
    pub bars: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Song {
    pub name: String,
    pub steps: Vec<SongStep>,
    #[serde(default = "default_true")]
    pub loop_song: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PatternFile {
    #[serde(default)]
    patterns: BTreeMap<String, SavedPattern>,
    #[serde(default)]
    songs: BTreeMap<String, Song>,
}

fn validate_store_name(raw: &str, kind: &str) -> Result<String, String> {
    let clean = raw.trim().to_string();
    if clean.is_empty() || clean.len() > 64 || clean.contains('/') || clean.contains('\\') {
        return Err(format!("{kind} name must be 1..=64 chars without '/' or '\\'"));
    }
    Ok(clean)
}

/// JSON-backed pattern preset & song library (`drumbrute-patterns.json`).
pub struct PatternStore {
    path: PathBuf,
    patterns: BTreeMap<String, SavedPattern>,
    songs: BTreeMap<String, Song>,
}

impl PatternStore {
    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            path: PathBuf::new(),
            patterns: BTreeMap::new(),
            songs: BTreeMap::new(),
        }
    }

    pub fn load(path: PathBuf) -> Result<Self, String> {
        if !path.exists() {
            return Ok(Self {
                path,
                patterns: BTreeMap::new(),
                songs: BTreeMap::new(),
            });
        }
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        let parsed: PatternFile = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid pattern JSON {}: {e}", path.display()))?;
        Ok(Self {
            path,
            patterns: parsed.patterns,
            songs: parsed.songs,
        })
    }

    pub fn list(&self) -> Vec<SavedPattern> {
        self.patterns.values().cloned().collect()
    }

    pub fn get(&self, name: &str) -> Option<&SavedPattern> {
        self.patterns.get(name)
    }

    #[allow(dead_code)]
    pub fn find_by_slot(&self, bank: u8, slot: u8) -> Option<&SavedPattern> {
        self.patterns
            .values()
            .find(|p| p.bank == Some(bank) && p.slot == Some(slot))
    }

    fn clear_slot_collision(&mut self, keep_name: &str, bank: u8, slot: u8) {
        for existing in self.patterns.values_mut() {
            if existing.name != keep_name
                && existing.bank == Some(bank)
                && existing.slot == Some(slot)
            {
                existing.bank = None;
                existing.slot = None;
            }
        }
    }

    pub fn save(&mut self, mut entry: SavedPattern) -> Result<SavedPattern, String> {
        let clean = validate_store_name(&entry.name, "pattern")?;
        if let Some((b, s)) = validate_bank_slot(entry.bank, entry.slot)? {
            self.clear_slot_collision(&clean, b, s);
        }
        entry.name = clean.clone();
        self.patterns.insert(clean, entry.clone());
        self.persist()?;
        Ok(entry)
    }

    pub fn delete(&mut self, name: &str) -> Result<bool, String> {
        if self.patterns.remove(name).is_some() {
            self.persist()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn list_songs(&self) -> Vec<Song> {
        self.songs.values().cloned().collect()
    }

    pub fn get_song(&self, name: &str) -> Option<&Song> {
        self.songs.get(name)
    }

    pub fn save_song(&mut self, mut song: Song) -> Result<Song, String> {
        let clean = validate_store_name(&song.name, "song")?;
        if song.steps.is_empty() {
            return Err("song must contain at least 1 step".to_string());
        }
        for step in &song.steps {
            if step.pattern.trim().is_empty() {
                return Err("song step pattern name cannot be empty".to_string());
            }
            if step.bars == 0 {
                return Err(format!("song step '{}' must have bars >= 1", step.pattern));
            }
        }
        song.name = clean.clone();
        self.songs.insert(clean, song.clone());
        self.persist()?;
        Ok(song)
    }

    pub fn delete_song(&mut self, name: &str) -> Result<bool, String> {
        if self.songs.remove(name).is_some() {
            self.persist()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    #[cfg(test)]
    pub fn upsert(&mut self, entry: SavedPattern) -> Result<SavedPattern, String> {
        self.save(entry)
    }

    #[cfg(test)]
    pub fn upsert_song(&mut self, song: Song) -> Result<Song, String> {
        self.save_song(song)
    }

    pub fn export_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(&PatternFile {
            patterns: self.patterns.clone(),
            songs: self.songs.clone(),
        })
        .map_err(|e| format!("failed to serialize patterns: {e}"))
    }

    pub fn import_library(
        &mut self,
        patterns: BTreeMap<String, SavedPattern>,
        songs: BTreeMap<String, Song>,
        replace: bool,
    ) -> Result<(usize, usize), String> {
        let mut validated_patterns = Vec::with_capacity(patterns.len());
        for (key, mut p) in patterns {
            if p.name.trim().is_empty() {
                p.name = key;
            }
            let clean = validate_store_name(&p.name, "pattern")?;
            let _ = validate_bank_slot(p.bank, p.slot)?;
            let _ = p.to_pattern()?;
            p.name = clean;
            validated_patterns.push(p);
        }

        let mut validated_songs = Vec::with_capacity(songs.len());
        for (key, mut s) in songs {
            if s.name.trim().is_empty() {
                s.name = key;
            }
            let clean = validate_store_name(&s.name, "song")?;
            if s.steps.is_empty() {
                return Err(format!("song '{clean}' must contain at least 1 step"));
            }
            for step in &s.steps {
                if step.pattern.trim().is_empty() {
                    return Err(format!("song '{clean}' has an empty step pattern name"));
                }
                if step.bars == 0 {
                    return Err(format!("song '{clean}' step '{}' must have bars >= 1", step.pattern));
                }
            }
            s.name = clean;
            validated_songs.push(s);
        }

        if replace {
            self.patterns.clear();
            self.songs.clear();
        }
        let pat_count = validated_patterns.len();
        let song_count = validated_songs.len();
        for p in validated_patterns {
            if let (Some(b), Some(s)) = (p.bank, p.slot) {
                self.clear_slot_collision(&p.name, b, s);
            }
            self.patterns.insert(p.name.clone(), p);
        }
        for s in validated_songs {
            self.songs.insert(s.name.clone(), s);
        }
        self.persist()?;
        Ok((pat_count, song_count))
    }

    fn persist(&self) -> Result<(), String> {
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
        }
        let raw = self.export_json()?;
        std::fs::write(&self.path, raw)
            .map_err(|e| format!("failed to write {}: {e}", self.path.display()))
    }
}

fn validate_bank_slot(bank: Option<u8>, slot: Option<u8>) -> Result<Option<(u8, u8)>, String> {
    match (bank, slot) {
        (Some(b), Some(s)) => {
            if b > 3 || s > 15 {
                return Err(format!(
                    "bank must be 0..=3 (A..D) and slot 0..=15 (got {b}:{s})"
                ));
            }
            Ok(Some((b, s)))
        }
        (None, None) => Ok(None),
        _ => Err("bank and slot must both be set or both omitted".to_string()),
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

    #[test]
    fn cycle_step_and_resize_steps_work() {
        let mut pat = Pattern::default();
        assert_eq!(pat.cycle_step("clap", 2), 90);
        assert_eq!(pat.cycle_step("clap", 2), 120);
        assert_eq!(pat.cycle_step("clap", 2), 45);
        assert_eq!(pat.cycle_step("clap", 2), 0);
        assert!(!pat.tracks.contains_key("clap"));

        assert!(pat.resize_steps(20).is_err());
        pat.resize_steps(48).unwrap();
        assert_eq!(pat.steps, 48);
        assert_eq!(pat.tracks["kick1"].len(), 48);
        assert_eq!(pat.tracks["kick1"][32], 120);

        pat.clear();
        assert!(pat.tracks.is_empty());
        assert_eq!(pat.steps, 48);
    }

    #[test]
    fn pattern_store_json_roundtrip_works() {
        let uniq = format!(
            "drumbrute_test_patterns_{}_{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(uniq);
        let _ = std::fs::remove_file(&path);

        let mut store = PatternStore::load(path.clone()).unwrap();
        assert!(store.list().is_empty());

        let mut pat = Pattern::default();
        pat.resize_steps(32).unwrap();
        let saved = SavedPattern::from_pattern("acid_set", &pat, Some(134.5));
        store.save(saved.clone()).unwrap();

        let reloaded = PatternStore::load(path.clone()).unwrap();
        let got = reloaded.get("acid_set").unwrap();
        assert_eq!(got, &saved);
        assert_eq!(got.to_pattern().unwrap().steps, 32);

        let mut store2 = reloaded;
        assert!(store2.delete("acid_set").unwrap());
        assert!(!store2.delete("missing").unwrap());
        assert!(PatternStore::load(path.clone()).unwrap().list().is_empty());

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn legacy_pattern_store_bank_slots_patch_sheet_and_songs_work() {
        let uniq = format!(
            "drumbrute_test_phase2_store_{}_{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(uniq);
        let legacy_json = r#"{
          "patterns": {
            "legacy_house": {
              "name": "legacy_house",
              "bpm": 124.0,
              "steps": 16,
              "voices": {
                "kick1": "X...X...X...X..."
              }
            }
          }
        }"#;
        std::fs::write(&path, legacy_json).unwrap();

        let mut store = PatternStore::load(path.clone()).unwrap();
        let leg = store.get("legacy_house").unwrap().to_pattern().unwrap();
        assert_eq!(leg.swing, 50);
        assert_eq!(leg.randomness, 0);
        assert_eq!(leg.time_division, TimeDivision::Sixteenth);
        assert!(!leg.polyrhythm);
        assert!(leg.patch_sheet.is_empty());

        // Bank A..D x 16 unique slot assignment & patch_sheet roundtrip.
        let mut pat1 = Pattern::default();
        pat1.swing = 64;
        pat1.patch_sheet.insert("filter.cutoff".into(), 0.42);
        let mut s1 = SavedPattern::from_pattern("groove_a", &pat1, Some(128.0));
        s1.bank = Some(1);
        s1.slot = Some(5);
        store.save(s1).unwrap();
        assert_eq!(store.find_by_slot(1, 5).map(|p| p.name.as_str()), Some("groove_a"));

        // Invalid or partial bank/slot fails.
        let mut bad = SavedPattern::from_pattern("bad_slot", &pat1, None);
        bad.bank = Some(4);
        bad.slot = Some(0);
        assert!(store.save(bad.clone()).is_err());
        bad.bank = Some(0);
        bad.slot = None;
        assert!(store.save(bad).is_err());

        // Reassigning (1, 5) clears (bank, slot) on groove_a.
        let mut s2 = SavedPattern::from_pattern("groove_b", &pat1, Some(130.0));
        s2.bank = Some(1);
        s2.slot = Some(5);
        store.save(s2).unwrap();
        assert_eq!(store.find_by_slot(1, 5).map(|p| p.name.as_str()), Some("groove_b"));
        let prev = store.get("groove_a").unwrap();
        assert_eq!((prev.bank, prev.slot), (None, None));

        // Songs validation & roundtrip.
        assert!(
            store
                .save_song(Song {
                    name: "empty".into(),
                    steps: vec![],
                    loop_song: true,
                })
                .is_err()
        );
        assert!(
            store
                .save_song(Song {
                    name: "zero_bars".into(),
                    steps: vec![SongStep {
                        pattern: "groove_a".into(),
                        bars: 0,
                    }],
                    loop_song: true,
                })
                .is_err()
        );
        let song = Song {
            name: "club_set".into(),
            steps: vec![
                SongStep {
                    pattern: "groove_a".into(),
                    bars: 2,
                },
                SongStep {
                    pattern: "groove_b".into(),
                    bars: 4,
                },
            ],
            loop_song: false,
        };
        store.save_song(song.clone()).unwrap();

        let mut reloaded = PatternStore::load(path.clone()).unwrap();
        assert_eq!(reloaded.get_song("club_set"), Some(&song));
        assert_eq!(reloaded.list_songs().len(), 1);
        assert_eq!(
            reloaded.get("groove_b").unwrap().patch_sheet.get("filter.cutoff"),
            Some(&0.42)
        );
        assert!(reloaded.delete_song("club_set").unwrap());
        assert!(reloaded.list_songs().is_empty());

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn copy_bar_erase_voice_and_last_step_work() {
        let mut pat = Pattern::default();
        assert_eq!(pat.steps, 16);
        pat.set_voice_last_step("hat_closed", 7).unwrap();
        assert!(pat.set_voice_last_step("hat_closed", 17).is_err());

        // Copy bar 1 -> bar 2 automatically expands 16 -> 32 steps.
        pat.copy_bar(0, 1).unwrap();
        assert_eq!(pat.steps, 32);
        assert_eq!(pat.tracks["kick1"][0], 120);
        assert_eq!(pat.tracks["kick1"][16], 120);
        assert_eq!(pat.tracks["snare"][4], 120);
        assert_eq!(pat.tracks["snare"][20], 120);

        // Resizing back to 16 clamps or keeps <=16 voice_lengths cleanly.
        pat.set_voice_last_step("snare", 24).unwrap();
        pat.resize_steps(16).unwrap();
        assert_eq!(pat.voice_lengths.get("snare"), Some(&16));

        assert!(pat.clear_voice("snare"));
        assert!(!pat.tracks.contains_key("snare"));
        assert!(pat.tracks.contains_key("kick1"));
    }

    #[test]
    fn import_library_validates_and_deduplicates_bank_slots() {
        let mut store = PatternStore::in_memory();
        let make_pat = |name: &str, bank: Option<u8>, slot: Option<u8>| {
            let mut voices = BTreeMap::new();
            voices.insert("kick1".to_string(), "X...X...X...X...".to_string());
            SavedPattern {
                name: name.to_string(),
                steps: 16,
                voices,
                bpm: Some(128.0),
                bank,
                slot,
                swing: 50,
                randomness: 0,
                time_division: TimeDivision::Sixteenth,
                polyrhythm: false,
                voice_lengths: BTreeMap::new(),
                voice_swing: BTreeMap::new(),
                voice_randomness: BTreeMap::new(),
                patch_sheet: BTreeMap::new(),
            }
        };

        store.save(make_pat("existing_a1", Some(0), Some(0))).unwrap();

        // Out-of-range bank/slot fails atomically without mutating store.
        let mut bad_range = BTreeMap::new();
        bad_range.insert("bad".into(), make_pat("bad", Some(4), Some(0)));
        assert!(store.import_library(bad_range, BTreeMap::new(), false).is_err());
        assert_eq!(store.list().len(), 1);

        // Partial bank without slot fails atomically.
        let mut bad_half = BTreeMap::new();
        bad_half.insert("half".into(), make_pat("half", Some(1), None));
        assert!(store.import_library(bad_half, BTreeMap::new(), false).is_err());
        assert_eq!(store.list().len(), 1);

        // Colliding bank/slot clears both pre-existing and earlier imported duplicates.
        let mut batch = BTreeMap::new();
        batch.insert("alpha".into(), make_pat("alpha", Some(0), Some(0)));
        batch.insert("beta".into(), make_pat("beta", Some(0), Some(0)));
        let (p_cnt, s_cnt) = store.import_library(batch, BTreeMap::new(), false).unwrap();
        assert_eq!((p_cnt, s_cnt), (2, 0));

        assert_eq!(store.get("existing_a1").unwrap().bank, None);
        assert_eq!(store.get("existing_a1").unwrap().slot, None);
        assert_eq!(store.get("alpha").unwrap().bank, None);
        assert_eq!(store.get("alpha").unwrap().slot, None);
        assert_eq!(store.get("beta").unwrap().bank, Some(0));
        assert_eq!(store.get("beta").unwrap().slot, Some(0));
    }
}
