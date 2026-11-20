use crate::drumbrute::{
    DrumMap, Pattern, PatternMode, PatternStore, Song, TimeDivision, TransitionMode, VOICES,
};
use crate::link::LinkBridge;
use crate::midi::{MidiClockMsg, MidiClockTracker, MidiInputMsg, MidiSink, MmcCommand};
use crate::sysex::{
    ALL_PARAMS, ARTURIA_PAGE, DEVICE_INQUIRY, HardwareConfig, build_read, voice_for_drum_map_param,
};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const MAX_MIDI_LOG: usize = 16;
const MAX_AUDIO_HITS: usize = 32;
const LIVE_FLASH_WINDOW: Duration = Duration::from_millis(120);
const DEFAULT_RNG_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

pub fn swing_delay_pulses(swing: u8, pps: u8) -> u8 {
    (((swing.clamp(50, 75) - 50) as u32 * pps as u32 + 25) / 50)
        .min(pps.saturating_sub(1) as u32) as u8
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepRepeatState {
    pub length: usize,
    pub anchor_step: usize,
    pub offset: usize,
}

#[derive(Debug, Clone)]
struct PendingSwungHit {
    voice: String,
    channel: u8,
    note: u8,
    velocity: u8,
    pulses_left: u8,
}

#[derive(Debug, Clone)]
pub struct ActiveSongEntry {
    pub pattern: Pattern,
    pub bars: u16,
}

#[derive(Debug, Clone)]
pub struct ActiveSong {
    pub name: String,
    pub entries: Vec<ActiveSongEntry>,
    pub current_index: usize,
    pub bars_remaining: u16,
    pub loop_song: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActiveSongSnapshot {
    pub name: String,
    pub entry_index: usize,
    pub total_entries: usize,
    pub bars_remaining: u16,
    pub loop_song: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MidiLogEntry {
    pub dir: String,
    pub step: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AudioHit {
    pub seq: u64,
    pub voice: String,
    pub velocity: u8,
    pub source: String, // "seq" | "roller" | "pad" | "midi_in" | "metro"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockSource {
    #[default]
    Internal,
    Link,
    Drumbrute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RollerDivision {
    Quarter,
    Eighth,
    Sixteenth,
    ThirtySecond,
}

impl RollerDivision {
    pub fn from_cc_value(value: u8) -> Option<Self> {
        match value {
            0 => None,
            1..=37 => Some(Self::Quarter),
            38..=62 => Some(Self::Eighth),
            63..=87 => Some(Self::Sixteenth),
            _ => Some(Self::ThirtySecond),
        }
    }

    pub fn pulses(self) -> u32 {
        match self {
            Self::Quarter => 24,
            Self::Eighth => 12,
            Self::Sixteenth => 6,
            Self::ThirtySecond => 3,
        }
    }
}

#[derive(Debug, Clone)]
pub struct QueuedTransition {
    pub target: Pattern,
    pub mode: TransitionMode,
    /// Whether we are currently inside the active morph/fill stage.
    pub active_stage: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SequencerSnapshot {
    pub playing: bool,
    pub paused: bool,
    pub recording: bool,
    pub roller_division: Option<RollerDivision>,
    pub bpm: f64,
    pub bar: u64,
    pub step_in_bar: usize,
    pub step_index: usize,
    pub pattern_name: String,
    pub pattern_steps: usize,
    pub pattern_notation: BTreeMap<String, String>,
    pub time_division: TimeDivision,
    pub swing: u8,
    pub randomness: u8,
    pub polyrhythm: bool,
    pub voice_lengths: BTreeMap<String, usize>,
    pub voice_swing: BTreeMap<String, u8>,
    pub voice_randomness: BTreeMap<String, u8>,
    pub voice_steps: BTreeMap<String, usize>,
    pub step_repeat_len: Option<usize>,
    pub accent_paint: bool,
    pub active_song: Option<ActiveSongSnapshot>,
    pub patch_sheet: BTreeMap<String, f32>,
    pub has_previous: bool,
    pub queued_pattern: Option<String>,
    pub queued_transition: Option<TransitionMode>,
    pub muted_voices: Vec<String>,
    pub soloed_voices: Vec<String>,
    pub active_voices: Vec<String>,
    pub midi_port: String,
    pub clock_source: ClockSource,
    pub send_clock: bool,
    pub link_peers: u64,
    pub midi_in_port: Option<String>,
    pub recent_midi: Vec<MidiLogEntry>,
    pub roller_cc: u8,
    pub roller_tx_hw: bool,
    pub hardware_firmware: Option<String>,
    pub hardware_synced: usize,
    pub hit_seq: u64,
    pub recent_hits: Vec<AudioHit>,
}

pub struct SequencerState {
    pub playing: bool,
    pub paused: bool,
    pub recording: bool,
    pub roller: Option<RollerDivision>,
    pub roller_cc: u8,
    pub roller_tx_hw: bool,
    pub clock_source: ClockSource,
    pub send_clock: bool,
    pub bpm: f64,
    pub step_index: usize,
    pub total_steps: u64,
    pub sub_tick: u8,
    pub bar_count: u64,
    pub current: Pattern,
    pub previous: Option<Pattern>,
    pub queued: Option<QueuedTransition>,
    pub muted: HashSet<String>,
    pub soloed: HashSet<String>,
    pub step_repeat: Option<StepRepeatState>,
    pub accent_paint: bool,
    pub active_song: Option<ActiveSong>,
    pub drum_map: DrumMap,
    pub hardware: HardwareConfig,
    pub pending_nudge_ms: i64,
    active_notes: Vec<(u8, u8)>,
    pending_swung_hits: Vec<PendingSwungHit>,
    last_played_step: Option<usize>,
    last_played_total_steps: Option<u64>,
    current_step_hits: Vec<(String, u8)>,
    last_nonempty_hits: Vec<(String, u8)>,
    live_flash_hits: Vec<(String, Instant)>,
    roller_hits: Vec<(String, u8)>,
    roller_pulse: u32,
    recent_midi: VecDeque<MidiLogEntry>,
    hit_seq: u64,
    recent_hits: VecDeque<AudioHit>,
    rng_state: u64,
    tap_times: VecDeque<Instant>,
}

impl SequencerState {
    #[cfg(test)]
    pub fn new(bpm: f64, drum_map: DrumMap) -> Self {
        Self::with_clock_config(bpm, drum_map, ClockSource::Internal, false)
    }

    pub fn with_clock_config(
        bpm: f64,
        drum_map: DrumMap,
        clock_source: ClockSource,
        send_clock: bool,
    ) -> Self {
        Self {
            playing: false,
            paused: false,
            recording: false,
            roller: None,
            roller_cc: 9,
            roller_tx_hw: false,
            clock_source,
            send_clock,
            bpm: bpm.clamp(40.0, 240.0),
            step_index: 0,
            total_steps: 0,
            sub_tick: 0,
            bar_count: 0,
            current: Pattern::default(),
            previous: None,
            queued: None,
            muted: HashSet::new(),
            soloed: HashSet::new(),
            step_repeat: None,
            accent_paint: false,
            active_song: None,
            drum_map,
            hardware: HardwareConfig::default(),
            pending_nudge_ms: 0,
            active_notes: Vec::new(),
            pending_swung_hits: Vec::new(),
            last_played_step: None,
            last_played_total_steps: None,
            current_step_hits: Vec::new(),
            last_nonempty_hits: Vec::new(),
            live_flash_hits: Vec::new(),
            roller_hits: Vec::new(),
            roller_pulse: 0,
            recent_midi: VecDeque::with_capacity(MAX_MIDI_LOG),
            hit_seq: 0,
            recent_hits: VecDeque::with_capacity(MAX_AUDIO_HITS),
            rng_state: DEFAULT_RNG_SEED,
            tap_times: VecDeque::with_capacity(4),
        }
    }

    #[cfg(test)]
    pub fn set_rng_seed(&mut self, seed: u64) {
        self.rng_state = seed;
    }

    fn next_u64(&mut self) -> u64 {
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }

    pub fn is_voice_audible(&self, voice: &str) -> bool {
        if !self.soloed.is_empty() {
            self.soloed.contains(voice)
        } else {
            !self.muted.contains(voice)
        }
    }

    pub fn tap_tempo_at(&mut self, now: Instant) -> Option<f64> {
        let window = self
            .hardware
            .values
            .get(&0x12)
            .copied()
            .filter(|&v| matches!(v, 2..=4))
            .unwrap_or(4) as usize;
        if let Some(&last) = self.tap_times.back()
            && now.duration_since(last) > Duration::from_millis(2500)
        {
            self.tap_times.clear();
        }
        self.tap_times.push_back(now);
        while self.tap_times.len() > window {
            self.tap_times.pop_front();
        }
        if self.tap_times.len() >= 2 {
            let first = *self.tap_times.front().unwrap();
            let last = *self.tap_times.back().unwrap();
            let spans = (self.tap_times.len() - 1) as f64;
            let avg_secs = last.duration_since(first).as_secs_f64() / spans;
            if avg_secs > 0.05 {
                let raw = (60.0 / avg_secs).clamp(40.0, 240.0);
                self.bpm = (raw * 10.0).round() / 10.0;
                return Some(self.bpm);
            }
        }
        None
    }

    pub fn record_live_flash(&mut self, voice: &str) {
        let now = Instant::now();
        self.live_flash_hits
            .retain(|(v, ts)| v != voice && now.duration_since(*ts) < LIVE_FLASH_WINDOW);
        self.live_flash_hits.push((voice.to_string(), now));
    }

    pub fn record_audio_hit(&mut self, voice: &str, velocity: u8, source: &str) {
        self.hit_seq = self.hit_seq.wrapping_add(1);
        if self.recent_hits.len() >= MAX_AUDIO_HITS {
            self.recent_hits.pop_front();
        }
        self.recent_hits.push_back(AudioHit {
            seq: self.hit_seq,
            voice: voice.to_string(),
            velocity: velocity.clamp(1, 127),
            source: source.to_string(),
        });
    }

    fn record_metro_beat(&mut self, step_total: u64) {
        let spb = self.current.time_division.steps_per_beat() as u64;
        if spb > 0 && step_total.is_multiple_of(spb) {
            let vel = if (step_total / spb).is_multiple_of(4) {
                127
            } else {
                85
            };
            self.record_audio_hit("metro", vel, "metro");
        }
    }

    pub fn clear_pattern(&mut self) {
        self.previous = Some(self.current.clone());
        self.current.clear();
        self.queued = None;
        self.current_step_hits.clear();
    }

    /// Store a DrumBrute `0x41` register value and auto-sync DrumMap / Roller CC / MIDI channel.
    pub fn apply_hardware_param_value(&mut self, param: u8, value: u8) {
        self.hardware.values.insert(param, value);
        match param {
            0x06 if value <= 15 => {
                self.drum_map.channel = value;
            }
            0x25 if value <= 127 => {
                self.roller_cc = value;
            }
            _ => {
                if let Some(voice) = voice_for_drum_map_param(param) {
                    self.drum_map.notes.insert(voice.to_string(), value & 0x7F);
                }
            }
        }
    }

    pub fn push_midi_log(&mut self, dir: &str, summary: impl Into<String>) {
        if self.recent_midi.len() >= MAX_MIDI_LOG {
            self.recent_midi.pop_front();
        }
        let step = format!("{}.{}", self.bar_count + 1, (self.step_index % 16) + 1);
        self.recent_midi.push_back(MidiLogEntry {
            dir: dir.to_string(),
            step,
            summary: summary.into(),
        });
    }

    pub fn snapshot(
        &self,
        midi_port: &str,
        link_peers: u64,
        midi_in_port: Option<&str>,
    ) -> SequencerSnapshot {
        let mut muted_voices: Vec<String> = self.muted.iter().cloned().collect();
        muted_voices.sort();
        let mut soloed_voices: Vec<String> = self.soloed.iter().cloned().collect();
        soloed_voices.sort();
        let now = Instant::now();
        let mut active_voices: Vec<String> = Vec::new();
        if self.playing {
            for (v, _) in &self.current_step_hits {
                if !active_voices.contains(v) {
                    active_voices.push(v.clone());
                }
            }
        }
        for (v, ts) in &self.live_flash_hits {
            if now.duration_since(*ts) < LIVE_FLASH_WINDOW && !active_voices.contains(v) {
                active_voices.push(v.clone());
            }
        }
        let display_step = if self.playing || self.paused {
            self.last_played_step.unwrap_or(self.step_index)
        } else {
            self.step_index
        } % self.current.steps.max(1);
        let ref_total = if self.playing || self.paused {
            self.last_played_total_steps.unwrap_or(self.total_steps)
        } else {
            self.total_steps
        };
        let mut voice_steps = BTreeMap::new();
        for &(voice, _) in VOICES {
            let len = self.current.effective_voice_length(voice);
            let vs = if self.step_repeat.is_none() && self.current.polyrhythm {
                (ref_total as usize) % len
            } else {
                display_step % len
            };
            voice_steps.insert(voice.to_string(), vs);
        }
        let active_song = self.active_song.as_ref().map(|s| ActiveSongSnapshot {
            name: s.name.clone(),
            entry_index: s.current_index,
            total_entries: s.entries.len(),
            bars_remaining: s.bars_remaining,
            loop_song: s.loop_song,
        });
        SequencerSnapshot {
            playing: self.playing,
            paused: self.paused,
            recording: self.recording,
            roller_division: self.roller,
            bpm: self.bpm,
            bar: self.bar_count + 1,
            step_in_bar: (display_step % 16) + 1,
            step_index: display_step,
            pattern_name: self.current.name.clone(),
            pattern_steps: self.current.steps,
            pattern_notation: self.current.to_notation(),
            time_division: self.current.time_division,
            swing: self.current.swing,
            randomness: self.current.randomness,
            polyrhythm: self.current.polyrhythm,
            voice_lengths: self.current.voice_lengths.clone(),
            voice_swing: self.current.voice_swing.clone(),
            voice_randomness: self.current.voice_randomness.clone(),
            voice_steps,
            step_repeat_len: self.step_repeat.map(|sr| sr.length),
            accent_paint: self.accent_paint,
            active_song,
            patch_sheet: self.current.patch_sheet.clone(),
            has_previous: self.previous.is_some(),
            queued_pattern: self.queued.as_ref().map(|q| q.target.name.clone()),
            queued_transition: self.queued.as_ref().map(|q| q.mode),
            muted_voices,
            soloed_voices,
            active_voices,
            midi_port: midi_port.to_string(),
            clock_source: self.clock_source,
            send_clock: self.send_clock,
            link_peers,
            midi_in_port: midi_in_port.map(str::to_string),
            recent_midi: self.recent_midi.iter().cloned().collect(),
            roller_cc: self.roller_cc,
            roller_tx_hw: self.roller_tx_hw,
            hardware_firmware: self.hardware.firmware.clone(),
            hardware_synced: self.hardware.values.len(),
            hit_seq: self.hit_seq,
            recent_hits: self.recent_hits.iter().cloned().collect(),
        }
    }

    /// Start playback from bar 1, step 1 (idempotent while playing).
    pub fn start_playback(&mut self) -> bool {
        if self.playing {
            return false;
        }
        self.playing = true;
        self.paused = false;
        self.step_index = 0;
        self.total_steps = 0;
        self.last_played_step = None;
        self.last_played_total_steps = None;
        self.sub_tick = 0;
        self.bar_count = 0;
        self.pending_swung_hits.clear();
        true
    }

    /// Pause playback in place without rewinding bar/step counters.
    pub fn pause_playback(&mut self, sink: &dyn MidiSink) -> bool {
        if !self.playing {
            return false;
        }
        self.playing = false;
        self.paused = true;
        self.pending_swung_hits.clear();
        self.recent_hits.clear();
        self.flush_note_offs(sink);
        true
    }

    /// Resume playback from the current paused position.
    pub fn continue_playback(&mut self) -> bool {
        if self.playing {
            return false;
        }
        self.playing = true;
        self.paused = false;
        true
    }

    /// Stop playback and rewind back to bar 1, step 1.
    pub fn stop_playback(&mut self, sink: &dyn MidiSink) -> bool {
        let changed = self.playing
            || self.paused
            || self.step_index > 0
            || self.bar_count > 0
            || self.total_steps > 0
            || self.active_song.is_some();
        self.playing = false;
        self.paused = false;
        self.step_index = 0;
        self.total_steps = 0;
        self.last_played_step = None;
        self.last_played_total_steps = None;
        self.sub_tick = 0;
        self.bar_count = 0;
        self.roller = None;
        self.step_repeat = None;
        self.active_song = None;
        self.pending_swung_hits.clear();
        self.current_step_hits.clear();
        self.recent_hits.clear();
        self.flush_note_offs(sink);
        changed
    }

    pub fn queue_pattern(
        &mut self,
        incoming: Pattern,
        pattern_mode: PatternMode,
        transition: TransitionMode,
    ) {
        let target = match pattern_mode {
            PatternMode::Replace => incoming,
            PatternMode::Layer => self.current.layered_with(&incoming),
        };

        if transition == TransitionMode::Immediate || !self.playing {
            self.previous = Some(self.current.clone());
            self.current = target;
            self.queued = None;
            return;
        }

        self.queued = Some(QueuedTransition {
            target,
            mode: transition,
            active_stage: 0,
        });
    }

    pub fn revert_pattern(&mut self) -> Result<String, String> {
        let prev = self
            .previous
            .take()
            .ok_or_else(|| "no previous pattern to revert to".to_string())?;
        let name = prev.name.clone();
        self.queue_pattern(prev, PatternMode::Replace, TransitionMode::NextBar);
        Ok(name)
    }

    fn begin_step(&mut self) {
        if self.total_steps % 16 == 0 {
            if self.total_steps > 0 {
                self.bar_count += 1;
                if self.queued.is_none() {
                    self.advance_active_song();
                }
            }
            self.advance_bar_transition();
        }
    }

    fn advance_active_song(&mut self) {
        let Some(mut song) = self.active_song.take() else {
            return;
        };
        if song.entries.is_empty() {
            return;
        }
        if song.bars_remaining > 1 {
            song.bars_remaining -= 1;
            self.active_song = Some(song);
            return;
        }
        let next_idx = song.current_index + 1;
        let resolved_idx = if next_idx < song.entries.len() {
            Some(next_idx)
        } else if song.loop_song {
            Some(0)
        } else {
            None
        };
        let Some(idx) = resolved_idx else {
            self.push_midi_log("SYS", format!("Song '{}' finished", song.name));
            return;
        };
        song.current_index = idx;
        song.bars_remaining = song.entries[idx].bars.max(1);
        let next_pat = song.entries[idx].pattern.clone();
        let pat_name = next_pat.name.clone();
        self.previous = Some(self.current.clone());
        self.current = next_pat;
        self.step_index = 0;
        self.push_midi_log("SYS", format!("Song '{}' -> '{}'", song.name, pat_name));
        self.active_song = Some(song);
    }

    fn finish_step(&mut self) {
        self.step_index = (self.step_index + 1) % self.current.steps.max(16);
        self.total_steps = self.total_steps.wrapping_add(1);
    }

    /// Advance one 24-PPQN pulse, triggering steps, swung notes, or quantized Roller stutters.
    /// Returns `true` when visible UI state changed (step tick, swung note, or Roller hit/release).
    pub fn tick_pulse(&mut self, sink: &dyn MidiSink) -> bool {
        let pps = self.current.time_division.pulses_per_step();
        let gate_pulse = (pps / 2).max(1);

        if let Some(div) = self.roller {
            let mut notify = false;
            if self.sub_tick == 0 {
                self.begin_step();
                self.record_metro_beat(self.total_steps);
                let steps = self.current.steps.max(1);
                let play_step = if let Some(ref mut sr) = self.step_repeat {
                    let s = (sr.anchor_step + (sr.offset % sr.length.max(1))) % steps;
                    sr.offset = sr.offset.wrapping_add(1);
                    s
                } else {
                    self.step_index % steps
                };
                self.last_played_step = Some(play_step);
                self.last_played_total_steps = Some(self.total_steps);
                self.finish_step();
                notify = true;
            }
            let period = div.pulses();
            let phase = self.roller_pulse % period;
            if phase == 0 {
                self.flush_note_offs(sink);
                let ch = self.drum_map.channel;
                let mut active = Vec::new();
                for (voice, vel) in &self.roller_hits {
                    if self.is_voice_audible(voice)
                        && let Some(note) = self.drum_map.note_for(voice)
                    {
                        sink.send_note_on(ch, note, *vel);
                        self.active_notes.push((ch, note));
                        active.push((voice.clone(), *vel));
                    }
                }
                for (voice, vel) in &active {
                    self.record_audio_hit(voice, *vel, "roller");
                }
                self.current_step_hits = active;
                notify = true;
            } else if phase == (period / 2).max(1) {
                self.flush_note_offs(sink);
                self.current_step_hits.clear();
                notify = true;
            }
            self.roller_pulse = self.roller_pulse.wrapping_add(1);
            self.sub_tick = (self.sub_tick + 1) % pps;
            return notify;
        }

        let mut notify = false;
        if self.sub_tick == 0 {
            self.tick_step(sink);
            notify = true;
        } else {
            if self.sub_tick == gate_pulse {
                self.flush_note_offs(sink);
            }
            if !self.pending_swung_hits.is_empty() {
                let mut ready = Vec::new();
                let mut remaining = Vec::new();
                for mut hit in self.pending_swung_hits.drain(..) {
                    hit.pulses_left = hit.pulses_left.saturating_sub(1);
                    if hit.pulses_left == 0 {
                        ready.push(hit);
                    } else {
                        remaining.push(hit);
                    }
                }
                self.pending_swung_hits = remaining;
                if !ready.is_empty() {
                    for hit in ready {
                        sink.send_note_on(hit.channel, hit.note, hit.velocity);
                        self.active_notes.push((hit.channel, hit.note));
                        self.record_audio_hit(&hit.voice, hit.velocity, "seq");
                        self.current_step_hits.push((hit.voice, hit.velocity));
                    }
                    self.last_nonempty_hits = self.current_step_hits.clone();
                    notify = true;
                }
            }
        }
        self.sub_tick = (self.sub_tick + 1) % pps;
        notify
    }

    /// Update the active Roller division from an incoming DrumBrute CC 9 value.
    pub fn set_roller_cc(&mut self, value: u8) {
        let next = RollerDivision::from_cc_value(value);
        if self.roller.is_none() && next.is_some() {
            self.roller_pulse = 0;
            self.roller_hits = if self.last_nonempty_hits.is_empty() {
                vec![("snare".to_string(), 100)]
            } else {
                self.last_nonempty_hits.clone()
            };
        }
        self.roller = next;
    }

    /// Quantize and record an incoming MIDI NoteOn into the active pattern while armed.
    pub fn record_live_note(&mut self, channel: u8, note: u8, velocity: u8) -> Option<(String, usize)> {
        if !self.recording {
            return None;
        }
        let voice = self.drum_map.voice_for_note(channel, note)?.to_string();
        let steps = self.current.steps.max(16);
        let pps = self.current.time_division.pulses_per_step();
        let target_step = if self.playing && self.sub_tick > 0 && self.sub_tick < pps / 2 {
            (self.step_index + steps - 1) % steps
        } else {
            self.step_index % steps
        };
        self.current.record_hit(&voice, target_step, velocity);
        Some((voice, target_step))
    }

    /// Advance one sequencer step, firing unswung MIDI NoteOn events and scheduling swung hits.
    pub fn tick_step(&mut self, sink: &dyn MidiSink) {
        self.flush_note_offs(sink);
        self.pending_swung_hits.clear();
        self.begin_step();
        self.record_metro_beat(self.total_steps);

        let steps = self.current.steps.max(1);
        let pps = self.current.time_division.pulses_per_step();
        let play_step = if let Some(ref mut sr) = self.step_repeat {
            let s = (sr.anchor_step + (sr.offset % sr.length.max(1))) % steps;
            sr.offset = sr.offset.wrapping_add(1);
            s
        } else {
            self.step_index % steps
        };
        self.last_played_step = Some(play_step);
        self.last_played_total_steps = Some(self.total_steps);

        let is_odd_step = (play_step % 2) == 1;
        let use_poly = self.step_repeat.is_none() && self.current.polyrhythm;
        let total_steps = self.total_steps as usize;

        let candidates: Vec<(String, u8, u8, u8)> = self
            .current
            .tracks
            .iter()
            .filter(|(voice, _)| self.is_voice_audible(voice))
            .map(|(voice, vels)| {
                let idx = if use_poly {
                    let len = self.current.effective_voice_length(voice);
                    total_steps % len
                } else {
                    play_step % steps
                };
                let base_vel = vels.get(idx).copied().unwrap_or(0);
                let swing = self.current.effective_swing(voice);
                let rand = self.current.effective_randomness(voice);
                (voice.clone(), base_vel, swing, rand)
            })
            .collect();

        let ch = self.drum_map.channel;
        let mut fired_hits = Vec::new();
        for (voice, base_vel, swing, r) in candidates {
            let vel = if r == 0 {
                base_vel
            } else {
                let rf = r as f64 / 100.0;
                let roll = self.next_f64();
                if base_vel > 0 {
                    if roll < rf * 0.45 {
                        0
                    } else {
                        let max_jit = (r as f64 * 0.35).round() as i32;
                        let delta = if max_jit > 0 {
                            ((self.next_u64() % (2 * max_jit as u64 + 1)) as i32) - max_jit
                        } else {
                            0
                        };
                        (base_vel as i32 + delta).clamp(20, 127) as u8
                    }
                } else if roll < rf * 0.25 {
                    35 + (self.next_u64() % 61) as u8
                } else {
                    0
                }
            };
            if vel == 0 {
                continue;
            }
            let Some(note) = self.drum_map.note_for(&voice) else {
                continue;
            };
            let delay = if is_odd_step {
                swing_delay_pulses(swing, pps)
            } else {
                0
            };
            if delay == 0 {
                sink.send_note_on(ch, note, vel);
                self.active_notes.push((ch, note));
                self.record_audio_hit(&voice, vel, "seq");
                fired_hits.push((voice, vel));
            } else {
                self.pending_swung_hits.push(PendingSwungHit {
                    voice,
                    channel: ch,
                    note,
                    velocity: vel,
                    pulses_left: delay,
                });
            }
        }

        self.current_step_hits = fired_hits.clone();
        if !fired_hits.is_empty() {
            self.last_nonempty_hits = fired_hits;
        }

        self.finish_step();
    }

    pub fn flush_note_offs(&mut self, sink: &dyn MidiSink) {
        for (ch, note) in self.active_notes.drain(..) {
            sink.send_note_off(ch, note);
        }
    }

    fn advance_bar_transition(&mut self) {
        let Some(mut q) = self.queued.take() else {
            return;
        };

        match q.mode {
            TransitionMode::Immediate | TransitionMode::NextBar => {
                self.previous = Some(self.current.clone());
                self.current = q.target;
            }
            TransitionMode::Fill1Bar => {
                if q.active_stage == 0 {
                    // Enter 1-bar turnaround fill on this bar.
                    self.previous = Some(self.current.clone());
                    self.current = self.current.build_turnaround_fill(&q.target);
                    q.active_stage = 1;
                    self.queued = Some(q);
                } else {
                    // Land the target pattern on beat 1 after the fill bar.
                    self.current = q.target;
                }
            }
            TransitionMode::Morph4Bars => {
                q.active_stage += 1;
                match q.active_stage {
                    1 => {
                        self.previous = Some(self.current.clone());
                        self.current = self.current.morph_stage(&q.target, 1);
                        self.queued = Some(q);
                    }
                    2 => {
                        let base = self.previous.as_ref().unwrap_or(&self.current);
                        self.current = base.morph_stage(&q.target, 2);
                        self.queued = Some(q);
                    }
                    3 => {
                        // Bar 3: fill turnaround before final drop.
                        self.current = self.current.build_turnaround_fill(&q.target);
                        self.queued = Some(q);
                    }
                    _ => {
                        self.current = q.target;
                    }
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct SequencerHandle {
    pub state: Arc<Mutex<SequencerState>>,
    pub sink: Arc<dyn MidiSink>,
    pub default_send_clock: bool,
    pub link: Option<Arc<LinkBridge>>,
    pub midi_in_port: Option<String>,
    pub state_tx: Arc<tokio::sync::watch::Sender<u64>>,
}

impl SequencerHandle {
    #[cfg(test)]
    pub fn new(bpm: f64, drum_map: DrumMap, sink: Arc<dyn MidiSink>, send_clock: bool) -> Self {
        Self::with_clock(
            bpm,
            drum_map,
            sink,
            send_clock,
            ClockSource::Internal,
            None,
            None,
        )
    }

    pub fn with_clock(
        bpm: f64,
        drum_map: DrumMap,
        sink: Arc<dyn MidiSink>,
        send_clock: bool,
        clock_source: ClockSource,
        link: Option<Arc<LinkBridge>>,
        midi_in_port: Option<String>,
    ) -> Self {
        let (state_tx, _) = tokio::sync::watch::channel(0u64);
        Self {
            state: Arc::new(Mutex::new(SequencerState::with_clock_config(
                bpm,
                drum_map,
                clock_source,
                send_clock,
            ))),
            sink,
            default_send_clock: send_clock,
            link,
            midi_in_port,
            state_tx: Arc::new(state_tx),
        }
    }

    pub fn notify_state(&self) {
        self.state_tx.send_modify(|v| *v = v.wrapping_add(1));
    }

    pub fn subscribe_state(&self) -> tokio::sync::watch::Receiver<u64> {
        self.state_tx.subscribe()
    }

    pub fn snapshot(&self) -> SequencerSnapshot {
        let peers = self.link.as_ref().map(|l| l.peers()).unwrap_or(0);
        self.state
            .lock()
            .unwrap()
            .snapshot(self.sink.port_name(), peers, self.midi_in_port.as_deref())
    }

    pub fn play(&self) {
        self.play_local(true);
    }

    pub fn stop(&self) {
        self.stop_local(true);
    }

    pub fn pause(&self) {
        let mut should_link_play = None;
        let active_clock = {
            let mut st = self.state.lock().unwrap();
            if st.playing {
                if st.pause_playback(self.sink.as_ref()) {
                    st.push_midi_log("SYS", "Transport Pause");
                    if st.send_clock {
                        self.sink.send_stop();
                    }
                    should_link_play = Some(false);
                }
            } else if st.paused && st.continue_playback() {
                st.push_midi_log("SYS", "Transport Continue");
                if st.send_clock && st.clock_source == ClockSource::Internal {
                    self.sink.send_continue();
                }
                should_link_play = Some(true);
            }
            st.clock_source
        };
        if let Some(lp) = should_link_play
            && active_clock != ClockSource::Internal
            && let Some(link) = &self.link
        {
            link.set_is_playing(lp);
        }
        self.notify_state();
    }

    fn play_local(&self, push_link: bool) {
        let active_clock = {
            let mut st = self.state.lock().unwrap();
            if st.paused {
                if st.continue_playback() {
                    st.push_midi_log("SYS", "Transport Continue");
                    if st.send_clock && st.clock_source == ClockSource::Internal {
                        self.sink.send_continue();
                    }
                }
            } else if st.start_playback() {
                st.push_midi_log("SYS", "Transport Play");
                if st.send_clock && st.clock_source == ClockSource::Internal {
                    self.sink.send_start();
                }
            }
            st.clock_source
        };
        if push_link
            && active_clock != ClockSource::Internal
            && let Some(link) = &self.link
        {
            link.set_is_playing(true);
        }
        self.notify_state();
    }

    fn stop_local(&self, push_link: bool) {
        let active_clock = {
            let mut st = self.state.lock().unwrap();
            if st.stop_playback(self.sink.as_ref()) {
                st.push_midi_log("SYS", "Transport Stop");
                if st.send_clock {
                    self.sink.send_stop();
                }
            }
            st.clock_source
        };
        if push_link
            && active_clock != ClockSource::Internal
            && let Some(link) = &self.link
        {
            link.set_is_playing(false);
        }
        self.notify_state();
    }

    pub fn toggle_recording(&self) -> bool {
        let rec = {
            let mut st = self.state.lock().unwrap();
            st.recording = !st.recording;
            let rec = st.recording;
            st.push_midi_log("SYS", if rec { "Record ARMED" } else { "Record OFF" });
            rec
        };
        self.notify_state();
        rec
    }

    pub fn set_clock_source(&self, source: ClockSource) -> Result<ClockSource, String> {
        if source == ClockSource::Drumbrute && self.midi_in_port.is_none() {
            return Err("no DrumBrute MIDI input port connected".to_string());
        }
        let mut st = self.state.lock().unwrap();
        if st.clock_source == source {
            return Ok(source);
        }
        let was_send_clock = st.send_clock;
        if st.stop_playback(self.sink.as_ref()) && was_send_clock {
            self.sink.send_stop();
        }
        st.clock_source = source;
        st.send_clock = match source {
            ClockSource::Drumbrute => false,
            ClockSource::Link => true,
            ClockSource::Internal => self.default_send_clock,
        };
        st.push_midi_log("SYS", format!("Clock -> {source:?}"));
        drop(st);
        if let Some(link) = &self.link {
            match source {
                ClockSource::Internal => link.set_enabled(false),
                ClockSource::Link => {
                    link.set_enabled(true);
                    let bpm = link.tempo();
                    self.state.lock().unwrap().bpm = bpm.clamp(40.0, 240.0);
                }
                ClockSource::Drumbrute => link.set_enabled(true),
            }
        }
        self.notify_state();
        Ok(source)
    }

    pub fn set_roller_cc(&self, value: u8) {
        let send_hw = {
            let mut st = self.state.lock().unwrap();
            st.set_roller_cc(value);
            let cc = st.roller_cc;
            st.push_midi_log("UI", format!("Roller CC {cc} = {value}"));
            st.roller_tx_hw.then_some((st.drum_map.channel, cc))
        };
        if let Some((ch, cc)) = send_hw {
            self.sink.send_cc(ch, cc, value);
        }
        self.notify_state();
    }

    pub fn toggle_roller_tx_hw(&self) -> bool {
        let on = {
            let mut st = self.state.lock().unwrap();
            st.roller_tx_hw = !st.roller_tx_hw;
            let on = st.roller_tx_hw;
            st.push_midi_log(
                "UI",
                if on {
                    "Roller TX -> HW ON"
                } else {
                    "Roller TX -> HW OFF"
                },
            );
            on
        };
        self.notify_state();
        on
    }

    pub fn hardware_config(&self) -> HardwareConfig {
        self.state.lock().unwrap().hardware.clone()
    }

    /// Query DrumBrute firmware version and all 43 `0x41` SysEx parameters in a paced background sweep.
    pub fn sync_hardware_settings(&self) {
        {
            let mut st = self.state.lock().unwrap();
            st.push_midi_log("SYS", format!("Syncing {} DrumBrute SysEx params", ALL_PARAMS.len()));
        }
        self.notify_state();
        let sink = self.sink.clone();
        std::thread::spawn(move || {
            sink.send_sysex(&DEVICE_INQUIRY);
            std::thread::sleep(Duration::from_millis(5));
            for spec in ALL_PARAMS {
                let pkt = build_read(spec.param);
                sink.send_sysex(&pkt);
                std::thread::sleep(Duration::from_millis(3));
            }
        });
    }

    /// Recall a hardware DrumBrute Bank (0..=3 = A..D) and Pattern (0..=15 = 1..16) via CC 0 + PC.
    pub fn send_hardware_program(&self, bank: u8, pattern: u8) -> Result<(), String> {
        if bank > 3 {
            return Err(format!("bank must be 0..=3 (A..D), got {bank}"));
        }
        if pattern > 15 {
            return Err(format!("pattern must be 0..=15 (1..16), got {pattern}"));
        }
        let ch = self.state.lock().unwrap().drum_map.channel;
        self.sink.send_cc(ch, 0, bank);
        self.sink.send_program_change(ch, pattern);
        let bank_char = (b'A' + bank) as char;
        {
            let mut st = self.state.lock().unwrap();
            st.push_midi_log("OUT", format!("HW Recall Bank {bank_char} Pattern {}", pattern + 1));
        }
        self.notify_state();
        Ok(())
    }

    /// Select a hardware DrumBrute Song (0..=15 = Song 1..16) via Song Select (0xF3).
    pub fn send_hardware_song(&self, song: u8) -> Result<(), String> {
        if song > 15 {
            return Err(format!("song must be 0..=15 (1..16), got {song}"));
        }
        self.sink.send_song_select(song);
        {
            let mut st = self.state.lock().unwrap();
            st.push_midi_log("OUT", format!("HW Song Select {}", song + 1));
        }
        self.notify_state();
        Ok(())
    }

    pub fn trigger_voice(&self, voice: &str, velocity: u8) {
        {
            let mut st = self.state.lock().unwrap();
            if let Some(note) = st.drum_map.note_for(voice) {
                let ch = st.drum_map.channel;
                let vel = velocity.clamp(1, 127);
                self.sink.send_note_on(ch, note, vel);
                self.sink.send_note_off(ch, note);
                st.record_live_flash(voice);
                st.record_audio_hit(voice, vel, "pad");
                st.push_midi_log("OUT", format!("Pad {voice} (#{note} vel {vel})"));
            }
        }
        self.notify_state();
    }

    pub fn toggle_step(&self, voice: &str, step_idx: usize) {
        {
            let mut st = self.state.lock().unwrap();
            if st.accent_paint {
                let accent_vel = st
                    .hardware
                    .values
                    .get(&0x20)
                    .copied()
                    .unwrap_or(120)
                    .clamp(120, 127);
                let steps = st.current.steps.max(1);
                let cur = st
                    .current
                    .tracks
                    .get(voice)
                    .and_then(|v| v.get(step_idx % steps).copied())
                    .unwrap_or(0);
                let next_vel = if cur >= accent_vel { 90 } else { accent_vel };
                st.current.set_step_velocity(voice, step_idx, next_vel);
                let step_num = (step_idx % steps) + 1;
                let sym = if next_vel >= accent_vel { 'X' } else { 'x' };
                st.push_midi_log("UI", format!("Accent {step_num} {voice} -> {sym}"));
            } else {
                st.current.toggle_step(voice, step_idx);
                let step_num = (step_idx % st.current.steps.max(1)) + 1;
                st.push_midi_log("UI", format!("Step {step_num} {voice}"));
            }
        }
        self.notify_state();
    }

    pub fn set_step_velocity(&self, voice: &str, step_idx: usize, velocity: u8) {
        {
            let mut st = self.state.lock().unwrap();
            st.current.set_step_velocity(voice, step_idx, velocity);
            let step_num = (step_idx % st.current.steps.max(1)) + 1;
            st.push_midi_log("UI", format!("Step {step_num} {voice} vel {}", velocity.min(127)));
        }
        self.notify_state();
    }

    pub fn cycle_step(&self, voice: &str, step_idx: usize) {
        {
            let mut st = self.state.lock().unwrap();
            let vel = st.current.cycle_step(voice, step_idx);
            let sym = match vel {
                0 => '.',
                1..=65 => 'o',
                66..=105 => 'x',
                _ => 'X',
            };
            let step_num = (step_idx % st.current.steps.max(1)) + 1;
            st.push_midi_log("UI", format!("Step {step_num} {voice} -> {sym}"));
        }
        self.notify_state();
    }

    pub fn clear_pattern(&self) {
        {
            let mut st = self.state.lock().unwrap();
            st.clear_pattern();
            st.push_midi_log("UI", "Clear pattern");
        }
        self.notify_state();
    }

    pub fn set_steps(&self, steps: usize) -> Result<(), String> {
        {
            let mut st = self.state.lock().unwrap();
            st.current.resize_steps(steps)?;
            st.step_index %= steps;
            if let Some(ref mut lp) = st.last_played_step {
                *lp %= steps;
            }
            if let Some(ref mut sr) = st.step_repeat {
                sr.anchor_step %= steps;
            }
            st.push_midi_log("UI", format!("Length -> {steps} steps"));
        }
        self.notify_state();
        Ok(())
    }

    pub fn tap_tempo(&self) -> Option<f64> {
        let (maybe_bpm, active_clock) = {
            let mut st = self.state.lock().unwrap();
            let res = st.tap_tempo_at(Instant::now());
            if let Some(bpm) = res {
                st.push_midi_log("UI", format!("Tap Tempo -> {bpm:.1} BPM"));
            } else {
                st.push_midi_log("UI", "Tap Tempo...");
            }
            (res, st.clock_source)
        };
        if let Some(bpm) = maybe_bpm
            && active_clock == ClockSource::Link
            && let Some(link) = &self.link
        {
            link.set_tempo(bpm);
        }
        self.notify_state();
        maybe_bpm
    }

    pub fn set_swing(&self, swing: u8, voice: Option<&str>) -> u8 {
        let clamped = swing.clamp(50, 75);
        {
            let mut st = self.state.lock().unwrap();
            if let Some(v) = voice.filter(|s| !s.is_empty()) {
                st.current.voice_swing.insert(v.to_string(), clamped);
                st.push_midi_log("UI", format!("Swing {v} -> {clamped}%"));
            } else {
                st.current.swing = clamped;
                st.push_midi_log("UI", format!("Swing -> {clamped}%"));
            }
        }
        self.notify_state();
        clamped
    }

    pub fn clear_voice_swing(&self, voice: &str) {
        {
            let mut st = self.state.lock().unwrap();
            if st.current.voice_swing.remove(voice).is_some() {
                st.push_midi_log("UI", format!("Swing {voice} -> Global"));
            }
        }
        self.notify_state();
    }

    pub fn set_randomness(&self, randomness: u8, voice: Option<&str>) -> u8 {
        let clamped = randomness.min(100);
        {
            let mut st = self.state.lock().unwrap();
            if let Some(v) = voice.filter(|s| !s.is_empty()) {
                st.current.voice_randomness.insert(v.to_string(), clamped);
                st.push_midi_log("UI", format!("Random {v} -> {clamped}%"));
            } else {
                st.current.randomness = clamped;
                st.push_midi_log("UI", format!("Random -> {clamped}%"));
            }
        }
        self.notify_state();
        clamped
    }

    pub fn clear_voice_randomness(&self, voice: &str) {
        {
            let mut st = self.state.lock().unwrap();
            if st.current.voice_randomness.remove(voice).is_some() {
                st.push_midi_log("UI", format!("Random {voice} -> Global"));
            }
        }
        self.notify_state();
    }

    pub fn set_time_division(&self, div: TimeDivision) {
        {
            let mut st = self.state.lock().unwrap();
            st.current.time_division = div;
            st.sub_tick = 0;
            st.push_midi_log("UI", format!("Time Div -> {div:?}"));
        }
        self.notify_state();
    }

    pub fn toggle_polyrhythm(&self) -> bool {
        let on = {
            let mut st = self.state.lock().unwrap();
            st.current.polyrhythm = !st.current.polyrhythm;
            let on = st.current.polyrhythm;
            st.push_midi_log("UI", if on { "Polyrhythm ON" } else { "Polyrhythm OFF" });
            on
        };
        self.notify_state();
        on
    }

    pub fn set_voice_last_step(&self, voice: &str, len: usize) -> Result<(), String> {
        {
            let mut st = self.state.lock().unwrap();
            st.current.set_voice_last_step(voice, len)?;
            if len == 0 {
                st.push_midi_log("UI", format!("Last Step {voice} -> Pattern"));
            } else {
                st.push_midi_log("UI", format!("Last Step {voice} -> {len}"));
            }
        }
        self.notify_state();
        Ok(())
    }

    pub fn set_step_repeat(&self, length: Option<usize>) -> Result<Option<usize>, String> {
        let resolved = match length {
            None | Some(0) => None,
            Some(l) if (1..=4).contains(&l) => Some(l),
            Some(l) => return Err(format!("step repeat length must be 1..=4 (got {l})")),
        };
        {
            let mut st = self.state.lock().unwrap();
            match resolved {
                None => {
                    st.step_repeat = None;
                    st.push_midi_log("UI", "Step Repeat OFF");
                }
                Some(len) => {
                    let steps = st.current.steps.max(1);
                    let anchor = match st.step_repeat {
                        Some(prev) => prev.anchor_step % steps,
                        None => {
                            if st.playing {
                                st.last_played_step.unwrap_or(st.step_index) % steps
                            } else {
                                st.step_index % steps
                            }
                        }
                    };
                    st.step_repeat = Some(StepRepeatState {
                        length: len,
                        anchor_step: anchor,
                        offset: 0,
                    });
                    st.push_midi_log("UI", format!("Step Repeat {len} st"));
                }
            }
        }
        self.notify_state();
        Ok(resolved)
    }

    pub fn toggle_solo(&self, voice: &str) -> bool {
        let on = {
            let mut st = self.state.lock().unwrap();
            let inserted = if !st.soloed.remove(voice) {
                st.soloed.insert(voice.to_string());
                true
            } else {
                false
            };
            st.push_midi_log(
                "UI",
                format!("Solo {voice} {}", if inserted { "ON" } else { "OFF" }),
            );
            inserted
        };
        self.notify_state();
        on
    }

    pub fn clear_solo(&self) {
        {
            let mut st = self.state.lock().unwrap();
            st.soloed.clear();
            st.push_midi_log("UI", "Clear Solo");
        }
        self.notify_state();
    }

    pub fn clear_mute_solo(&self) {
        {
            let mut st = self.state.lock().unwrap();
            st.muted.clear();
            st.soloed.clear();
            st.push_midi_log("UI", "Clear Mute + Solo");
        }
        self.notify_state();
    }

    pub fn clear_voice(&self, voice: &str) -> bool {
        let removed = {
            let mut st = self.state.lock().unwrap();
            st.previous = Some(st.current.clone());
            let removed = st.current.clear_voice(voice);
            st.push_midi_log("UI", format!("Erase {voice}"));
            removed
        };
        self.notify_state();
        removed
    }

    pub fn copy_bar(&self, from_bar: usize, to_bar: usize) -> Result<(), String> {
        {
            let mut st = self.state.lock().unwrap();
            let prev = st.current.clone();
            st.current.copy_bar(from_bar, to_bar)?;
            st.previous = Some(prev);
            st.push_midi_log("UI", format!("Copy Bar {} -> {}", from_bar + 1, to_bar + 1));
        }
        self.notify_state();
        Ok(())
    }

    pub fn toggle_accent_paint(&self) -> bool {
        let on = {
            let mut st = self.state.lock().unwrap();
            st.accent_paint = !st.accent_paint;
            let on = st.accent_paint;
            st.push_midi_log("UI", if on { "Accent Paint ON" } else { "Accent Paint OFF" });
            on
        };
        self.notify_state();
        on
    }

    pub fn set_patch_sheet(&self, patch_sheet: BTreeMap<String, f32>) {
        {
            let mut st = self.state.lock().unwrap();
            st.current.patch_sheet = patch_sheet;
            st.push_midi_log("UI", "Updated Patch Sheet");
        }
        self.notify_state();
    }

    pub fn start_song(&self, song: &Song, store: &PatternStore) -> Result<(), String> {
        let mut entries = Vec::with_capacity(song.steps.len());
        for step in &song.steps {
            let saved = store
                .get(&step.pattern)
                .ok_or_else(|| format!("pattern '{}' not found for song '{}'", step.pattern, song.name))?;
            let pat = saved.to_pattern()?;
            entries.push(ActiveSongEntry {
                pattern: pat,
                bars: step.bars.max(1),
            });
        }
        if entries.is_empty() {
            return Err(format!("song '{}' has no steps", song.name));
        }
        let first_pat = entries[0].pattern.clone();
        let first_bars = entries[0].bars;
        let active_clock = {
            let mut st = self.state.lock().unwrap();
            st.previous = Some(st.current.clone());
            st.current = first_pat;
            st.queued = None;
            st.active_song = Some(ActiveSong {
                name: song.name.clone(),
                entries,
                current_index: 0,
                bars_remaining: first_bars,
                loop_song: song.loop_song,
            });
            st.playing = false;
            st.paused = false;
            st.start_playback();
            st.push_midi_log("SYS", format!("Song '{}' started", song.name));
            if st.send_clock && st.clock_source == ClockSource::Internal {
                self.sink.send_start();
            }
            st.clock_source
        };
        if active_clock != ClockSource::Internal
            && let Some(link) = &self.link
        {
            link.set_is_playing(true);
        }
        self.notify_state();
        Ok(())
    }

    pub fn stop_song(&self) {
        {
            let mut st = self.state.lock().unwrap();
            if let Some(song) = st.active_song.take() {
                st.push_midi_log("SYS", format!("Song '{}' stopped", song.name));
            }
        }
        self.notify_state();
    }

    pub fn send_arturia_param(&self, param: u8, value: u8) -> Result<String, String> {
        let label = crate::midi::validate_arturia_param(param, value)?;
        let pkt = crate::midi::build_arturia_sysex_write(param, value);
        self.sink.send_sysex(&pkt);
        {
            let mut st = self.state.lock().unwrap();
            st.apply_hardware_param_value(param, value);
            st.push_midi_log("OUT", format!("SysEx 0x41{param:02x}={value} ({label})"));
        }
        self.notify_state();
        Ok(label)
    }

    pub fn set_bpm(&self, bpm: f64) -> f64 {
        let clamped = bpm.clamp(40.0, 240.0);
        let active_clock = {
            let mut st = self.state.lock().unwrap();
            st.bpm = clamped;
            st.clock_source
        };
        if active_clock == ClockSource::Link
            && let Some(link) = &self.link
        {
            link.set_tempo(clamped);
        }
        self.notify_state();
        clamped
    }

    pub fn nudge_ms(&self, delta_ms: i64) {
        {
            let mut st = self.state.lock().unwrap();
            st.pending_nudge_ms = (st.pending_nudge_ms + delta_ms).clamp(-250, 250);
        }
        self.notify_state();
    }

    /// Spawn the unified real-time sequencer thread (and MIDI input listener when connected).
    pub fn spawn_loop(
        &self,
        input_rx: Option<mpsc::Receiver<MidiInputMsg>>,
    ) -> std::thread::JoinHandle<()> {
        if let Some(rx) = input_rx {
            spawn_input_listener(self.clone(), rx);
        }
        let handle = self.clone();
        std::thread::spawn(move || run_sequencer_loop(&handle))
    }
}

fn spawn_input_listener(handle: SequencerHandle, rx: mpsc::Receiver<MidiInputMsg>) {
    std::thread::spawn(move || {
        let mut tracker = MidiClockTracker::default();
        let mut last_link_push = Instant::now() - Duration::from_secs(1);
        let mut last_pushed_bpm = 0.0_f64;
        let mut was_drumbrute_playing = false;

        while let Ok(msg) = rx.recv() {
            let source = handle.state.lock().unwrap().clock_source;
            if source == ClockSource::Drumbrute {
                let (playing, new_bpm, should_notify) = {
                    let mut st = handle.state.lock().unwrap();
                    let (bpm, notify) = apply_midi_input_msg_with_notify(
                        &mut st,
                        handle.sink.as_ref(),
                        &mut tracker,
                        true,
                        msg,
                    );
                    (st.playing, bpm, notify)
                };
                if should_notify {
                    handle.notify_state();
                }
                if let Some(link) = &handle.link {
                    if playing != was_drumbrute_playing {
                        was_drumbrute_playing = playing;
                        link.set_is_playing(playing);
                    }
                    if let Some(bpm) = new_bpm {
                        let elapsed = last_link_push.elapsed();
                        let delta = (bpm - last_pushed_bpm).abs();
                        if elapsed >= Duration::from_millis(45)
                            && (delta >= 0.05 || elapsed >= Duration::from_millis(250))
                        {
                            link.set_tempo(bpm);
                            last_pushed_bpm = bpm;
                            last_link_push = Instant::now();
                        }
                    }
                }
                continue;
            }

            was_drumbrute_playing = false;
            match msg {
                MidiInputMsg::Mmc(MmcCommand::Play) => {
                    handle
                        .state
                        .lock()
                        .unwrap()
                        .push_midi_log("IN", "MMC Play (06 02)");
                    handle.play();
                }
                MidiInputMsg::ControlChange {
                    channel: 0,
                    controller: 54,
                    value: 64..=127,
                } => {
                    handle
                        .state
                        .lock()
                        .unwrap()
                        .push_midi_log("IN", "Ch1 CC 54 Play");
                    handle.play();
                }
                MidiInputMsg::Mmc(MmcCommand::Stop) => {
                    handle
                        .state
                        .lock()
                        .unwrap()
                        .push_midi_log("IN", "MMC Stop (06 01)");
                    handle.stop();
                }
                MidiInputMsg::Mmc(MmcCommand::Pause) => {
                    handle
                        .state
                        .lock()
                        .unwrap()
                        .push_midi_log("IN", "MMC Pause (06 09)");
                    handle.pause();
                }
                MidiInputMsg::ControlChange {
                    channel: 0,
                    controller: 51,
                    value: 64..=127,
                } => {
                    handle
                        .state
                        .lock()
                        .unwrap()
                        .push_midi_log("IN", "Ch1 CC 51 Stop");
                    handle.stop();
                }
                other => {
                    let should_notify = {
                        let mut st = handle.state.lock().unwrap();
                        apply_midi_input_msg_with_notify(
                            &mut st,
                            handle.sink.as_ref(),
                            &mut tracker,
                            false,
                            other,
                        )
                        .1
                    };
                    if should_notify {
                        handle.notify_state();
                    }
                }
            }
        }
    });
}

fn run_sequencer_loop(handle: &SequencerHandle) {
    let mut next_tick = Instant::now();
    let mut was_link_playing = false;
    let mut last_link_playing = handle.link.as_ref().map(|l| l.is_playing()).unwrap_or(false);
    let mut next_pulse_index: i64 = 0;
    let mut nudge_offset_us: i64 = 0;

    loop {
        let (source, playing, send_clock, bpm, nudge_ms) = {
            let mut st = handle.state.lock().unwrap();
            let nudge = std::mem::take(&mut st.pending_nudge_ms);
            (st.clock_source, st.playing, st.send_clock, st.bpm, nudge)
        };

        match source {
            ClockSource::Drumbrute => {
                was_link_playing = false;
                last_link_playing = false;
                next_tick = Instant::now();
                std::thread::sleep(Duration::from_millis(25));
            }
            ClockSource::Internal => {
                was_link_playing = false;
                last_link_playing = false;
                let pulse_dur = Duration::from_secs_f64(60.0 / (bpm * 24.0));
                let ticked = if playing {
                    if send_clock {
                        handle.sink.send_clock();
                    }
                    handle.state.lock().unwrap().tick_pulse(handle.sink.as_ref())
                } else {
                    let mut st = handle.state.lock().unwrap();
                    if !st.paused {
                        st.sub_tick = 0;
                    }
                    next_tick = Instant::now();
                    false
                };
                if ticked {
                    handle.notify_state();
                }
                if nudge_ms > 0 {
                    next_tick += Duration::from_millis(nudge_ms as u64);
                } else if nudge_ms < 0 {
                    next_tick = next_tick
                        .checked_sub(Duration::from_millis((-nudge_ms) as u64))
                        .unwrap_or_else(Instant::now);
                }
                next_tick += pulse_dur;
                let now = Instant::now();
                if next_tick > now {
                    std::thread::sleep(next_tick - now);
                } else if now.duration_since(next_tick) > Duration::from_millis(200) {
                    next_tick = now;
                }
            }
            ClockSource::Link => {
                let Some(link) = handle.link.as_ref() else {
                    std::thread::sleep(Duration::from_millis(25));
                    continue;
                };
                let link_playing = link.is_playing();
                if link_playing != last_link_playing {
                    last_link_playing = link_playing;
                    if link_playing {
                        handle.play_local(false);
                    } else if !handle.state.lock().unwrap().paused {
                        handle.stop_local(false);
                    }
                }

                let playing = handle.state.lock().unwrap().playing;
                nudge_offset_us = (nudge_offset_us + nudge_ms * 1000).clamp(-250_000, 250_000);

                if !playing {
                    was_link_playing = false;
                    let tempo = link.tempo().clamp(40.0, 240.0);
                    let changed = {
                        let mut st = handle.state.lock().unwrap();
                        let diff = (st.bpm - tempo).abs();
                        st.bpm = tempo;
                        diff >= 0.05
                    };
                    if changed {
                        handle.notify_state();
                    }
                    std::thread::sleep(Duration::from_millis(25));
                    continue;
                }

                let now_micros = link.clock_micros();
                if !was_link_playing {
                    was_link_playing = true;
                    let (pps, steps_per_beat, steps) = {
                        let st = handle.state.lock().unwrap();
                        (
                            st.current.time_division.pulses_per_step() as i64,
                            st.current.time_division.steps_per_beat() as f64,
                            st.current.steps.max(16) as i64,
                        )
                    };
                    let (beat, tempo) = link.beat_and_tempo(now_micros);
                    let next_step = (beat * steps_per_beat).ceil() as i64;
                    next_pulse_index = next_step * pps;
                    {
                        let mut st = handle.state.lock().unwrap();
                        if st.total_steps == 0 && !st.paused {
                            st.step_index = next_step.rem_euclid(steps) as usize;
                        }
                        st.sub_tick = 0;
                        st.bpm = tempo.clamp(40.0, 240.0);
                    }
                    if send_clock {
                        handle.sink.send_start();
                    }
                }

                let target_beat = next_pulse_index as f64 / 24.0;
                let target_micros = link.time_at_beat(target_beat) + nudge_offset_us;
                let now_micros = link.clock_micros();

                if target_micros > now_micros {
                    let wait_us = (target_micros - now_micros).min(15_000) as u64;
                    std::thread::sleep(Duration::from_micros(wait_us));
                    continue;
                }

                if now_micros - target_micros > 200_000 {
                    let (pps, steps_per_beat) = {
                        let st = handle.state.lock().unwrap();
                        (
                            st.current.time_division.pulses_per_step() as i64,
                            st.current.time_division.steps_per_beat() as f64,
                        )
                    };
                    let (beat, _) = link.beat_and_tempo(now_micros);
                    next_pulse_index = ((beat * steps_per_beat).ceil() as i64) * pps;
                    continue;
                }

                if send_clock {
                    handle.sink.send_clock();
                }

                let (_, tempo) = link.beat_and_tempo(now_micros);
                let ticked = {
                    let mut st = handle.state.lock().unwrap();
                    let pps = st.current.time_division.pulses_per_step() as i64;
                    let sub = next_pulse_index.rem_euclid(pps) as u8;
                    if sub == 0 {
                        st.bpm = tempo.clamp(40.0, 240.0);
                    }
                    st.sub_tick = sub;
                    st.tick_pulse(handle.sink.as_ref())
                };
                if ticked {
                    handle.notify_state();
                }
                next_pulse_index += 1;
            }
        }
    }
}

/// Process an incoming hardware MIDI event (NoteOn overdub, Roller CC 9, MMC Record, and optional Clock).
/// Returns `(Some(bpm), should_notify)` for live SSE UI updates.
pub fn apply_midi_input_msg_with_notify(
    st: &mut SequencerState,
    sink: &dyn MidiSink,
    tracker: &mut MidiClockTracker,
    follow_clock: bool,
    msg: MidiInputMsg,
) -> (Option<f64>, bool) {
    match msg {
        MidiInputMsg::Clock(clock) if follow_clock => match clock {
            MidiClockMsg::Start => {
                st.start_playback();
                st.push_midi_log("IN", "Clock Start (0xFA)");
                (None, true)
            }
            MidiClockMsg::Continue => {
                st.continue_playback();
                st.push_midi_log("IN", "Clock Continue (0xFB)");
                (None, true)
            }
            MidiClockMsg::Stop => {
                st.stop_playback(sink);
                st.push_midi_log("IN", "Clock Stop (0xFC)");
                (None, true)
            }
            MidiClockMsg::Pulse(ts) => {
                let new_bpm = tracker.on_pulse(ts);
                if let Some(bpm) = new_bpm {
                    st.bpm = bpm;
                }
                let ticked = if st.playing {
                    st.tick_pulse(sink)
                } else {
                    false
                };
                (new_bpm, ticked || new_bpm.is_some())
            }
        },
        MidiInputMsg::Clock(_) => (None, false),
        MidiInputMsg::Mmc(cmd) => {
            let mut notify = true;
            match cmd {
                MmcCommand::RecordStart => {
                    st.recording = true;
                    st.push_midi_log("IN", "MMC Record Start (06 06)");
                }
                MmcCommand::RecordExit => {
                    st.recording = false;
                    st.push_midi_log("IN", "MMC Record Exit (06 07)");
                }
                MmcCommand::Play if !follow_clock => {
                    if st.paused {
                        st.continue_playback();
                    } else {
                        st.start_playback();
                    }
                    st.push_midi_log("IN", "MMC Play (06 02)");
                }
                MmcCommand::Stop if !follow_clock => {
                    st.stop_playback(sink);
                    st.push_midi_log("IN", "MMC Stop (06 01)");
                }
                MmcCommand::Pause if !follow_clock => {
                    st.pause_playback(sink);
                    st.push_midi_log("IN", "MMC Pause (06 09)");
                }
                MmcCommand::Play | MmcCommand::Stop | MmcCommand::Pause => {
                    notify = false;
                }
            }
            (None, notify)
        }
        MidiInputMsg::ControlChange {
            channel,
            controller,
            value,
        } => {
            if channel == st.drum_map.channel && controller == st.roller_cc {
                st.set_roller_cc(value);
                st.push_midi_log("IN", format!("Roller CC {controller} = {value}"));
            } else if !follow_clock && channel == 0 && value >= 64 {
                match controller {
                    54 => {
                        st.start_playback();
                        st.push_midi_log("IN", "Ch1 CC 54 Play");
                    }
                    51 => {
                        st.stop_playback(sink);
                        st.push_midi_log("IN", "Ch1 CC 51 Stop");
                    }
                    _ => {}
                }
            } else {
                st.push_midi_log("IN", format!("Ch{} CC {controller} = {value}", channel + 1));
            }
            (None, true)
        }
        MidiInputMsg::ArturiaParamReply { page, param, value } => {
            if page == ARTURIA_PAGE {
                st.apply_hardware_param_value(param, value);
                (None, true)
            } else {
                (None, false)
            }
        }
        MidiInputMsg::FirmwareVersion([a, b, c, d]) => {
            let ver = format!("{a}.{b}.{c}.{d}");
            st.hardware.firmware = Some(ver.clone());
            st.push_midi_log("IN", format!("DrumBrute FW {ver}"));
            (None, true)
        }
        MidiInputMsg::NoteOn {
            channel,
            note,
            velocity,
        } => {
            if let Some(voice) = st.drum_map.voice_for_note(channel, note).map(str::to_string) {
                st.record_live_flash(&voice);
                st.record_audio_hit(&voice, velocity, "midi_in");
                if let Some((_, step)) = st.record_live_note(channel, note, velocity) {
                    st.push_midi_log(
                        "IN",
                        format!("Rec {voice} step {} (vel {velocity})", (step % 16) + 1),
                    );
                } else {
                    st.push_midi_log("IN", format!("Note {note} ({voice}) vel {velocity}"));
                }
            } else {
                st.push_midi_log("IN", format!("Note {note} (unknown) vel {velocity}"));
            }
            (None, true)
        }
    }
}

/// Process an incoming hardware MIDI event and optionally return updated smoothed BPM.
#[cfg(test)]
pub fn apply_midi_input_msg(
    st: &mut SequencerState,
    sink: &dyn MidiSink,
    tracker: &mut MidiClockTracker,
    follow_clock: bool,
    msg: MidiInputMsg,
) -> Option<f64> {
    apply_midi_input_msg_with_notify(st, sink, tracker, follow_clock, msg).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drumbrute::SavedPattern;
    use crate::midi::{DryRunMidiSink, MidiEvent};

    #[test]
    fn bar_quantized_transition_waits_for_bar_boundary() {
        let sink = DryRunMidiSink::new(false);
        let mut st = SequencerState::new(128.0, DrumMap::default());
        st.playing = true;

        // Tick 4 steps into bar 1.
        for _ in 0..4 {
            st.tick_step(&sink);
        }
        assert_eq!(st.current.name, "init_house");

        let mut v = BTreeMap::new();
        v.insert("kick1".into(), "X.X.X.X.X.X.X.X.".into());
        let next = Pattern::from_notation("fast_techno", &v, None).unwrap();
        st.queue_pattern(next, PatternMode::Replace, TransitionMode::NextBar);

        // Steps 4..15 should still be init_house.
        for _ in 4..16 {
            st.tick_step(&sink);
            assert_eq!(st.current.name, "init_house");
        }

        // Step 16 (beat 1 of bar 2) switches cleanly.
        st.tick_step(&sink);
        assert_eq!(st.current.name, "fast_techno");
        let events = sink.take_events();
        assert!(events.iter().any(|e| matches!(e, MidiEvent::NoteOn { note: 36, .. })));
    }

    #[test]
    fn fill_1bar_plays_fill_then_target() {
        let sink = DryRunMidiSink::new(false);
        let mut st = SequencerState::new(128.0, DrumMap::default());
        st.playing = true;

        let mut v = BTreeMap::new();
        v.insert("kick1".into(), "X...X...X...X...".into());
        let next = Pattern::from_notation("drop_beat", &v, None).unwrap();
        st.queue_pattern(next, PatternMode::Replace, TransitionMode::Fill1Bar);

        // Bar 1 (step 0) enters fill.
        st.tick_step(&sink);
        assert_eq!(st.current.name, "init_house_fill");
        for _ in 1..16 {
            st.tick_step(&sink);
        }

        // Bar 2 (step 16) lands target.
        st.tick_step(&sink);
        assert_eq!(st.current.name, "drop_beat");
    }

    #[test]
    fn drumbrute_clock_msg_drives_steps_and_bpm() {
        let sink = DryRunMidiSink::new(false);
        let mut st = SequencerState::new(120.0, DrumMap::default());
        let mut tracker = MidiClockTracker::default();

        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            true,
            MidiInputMsg::Clock(MidiClockMsg::Start),
        );
        assert!(st.playing);

        let mut t = Instant::now();
        // 135 BPM at 24 PPQN.
        let pulse_us = 60_000_000.0 / (135.0 * 24.0);
        for _ in 0..12 {
            apply_midi_input_msg(
                &mut st,
                &sink,
                &mut tracker,
                true,
                MidiInputMsg::Clock(MidiClockMsg::Pulse(t)),
            );
            t += Duration::from_secs_f64(pulse_us / 1_000_000.0);
        }

        // 12 pulses = 2 16th-note steps (step 0 and step 1 fired, step_index now 2).
        assert_eq!(st.step_index, 2);
        assert!((st.bpm - 135.0).abs() < 0.2, "bpm={}", st.bpm);

        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            true,
            MidiInputMsg::Clock(MidiClockMsg::Stop),
        );
        assert!(!st.playing);
    }

    #[test]
    fn roller_cc9_triggers_quantized_stutters_until_released() {
        let sink = DryRunMidiSink::new(false);
        let mut st = SequencerState::new(128.0, DrumMap::default());
        let mut tracker = MidiClockTracker::default();
        st.playing = true;

        // Fire step 0 (kick1 + hat_closed) so last_step_hits captures them.
        st.tick_pulse(&sink);
        let _ = sink.take_events();

        // Touch 1/32 zone on Roller strip (CC 9 = 100 on Ch 10 / 9).
        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::ControlChange {
                channel: 9,
                controller: 9,
                value: 100,
            },
        );
        assert_eq!(st.roller, Some(RollerDivision::ThirtySecond));

        // 6 pulses = 1 step; at 3 pulses per 1/32 hit, kick1 (36) fires twice (pulse 0 & pulse 3).
        for _ in 0..6 {
            st.tick_pulse(&sink);
        }
        let kicks = sink
            .take_events()
            .into_iter()
            .filter(|e| matches!(e, MidiEvent::NoteOn { note: 36, .. }))
            .count();
        assert_eq!(kicks, 2, "expected 2 thirty-second roller kick hits in 6 pulses");
        assert_eq!(st.step_index, 2);

        // Release Roller strip (CC 9 = 0).
        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::ControlChange {
                channel: 9,
                controller: 9,
                value: 0,
            },
        );
        assert_eq!(st.roller, None);
    }

    #[test]
    fn mmc_record_arms_live_pad_overdub_with_halfstep_quantize() {
        let sink = DryRunMidiSink::new(false);
        let mut st = SequencerState::new(128.0, DrumMap::default());
        let mut tracker = MidiClockTracker::default();
        st.playing = true;

        // Notes while disarmed are ignored.
        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::NoteOn {
                channel: 9,
                note: 39,
                velocity: 120,
            },
        );
        assert!(!st.current.tracks.contains_key("clap"));

        // Arm via MMC Record Strobe (06 06).
        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::Mmc(MmcCommand::RecordStart),
        );
        assert!(st.recording);

        // Pulse once: step 0 fired -> step_index=1, sub_tick=1 -> late hit quantizes to step 0.
        st.tick_pulse(&sink);
        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::NoteOn {
                channel: 9,
                note: 39,
                velocity: 115,
            },
        );
        assert_eq!(st.current.tracks["clap"][0], 115);

        // Advance to sub_tick=4 -> early hit anticipates upcoming step 1.
        st.tick_pulse(&sink);
        st.tick_pulse(&sink);
        st.tick_pulse(&sink);
        assert_eq!(st.sub_tick, 4);
        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::NoteOn {
                channel: 9,
                note: 52,
                velocity: 88,
            },
        );
        assert_eq!(st.current.tracks["zap"][1], 88);

        // Disarm via MMC Record Exit (06 07).
        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::Mmc(MmcCommand::RecordExit),
        );
        assert!(!st.recording);

        // Stop CC 51 & Play CC 54 (Ch 1 / 0) + MMC Stop/Play start & stop playback in Internal/Link modes.
        st.step_index = 7;
        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::ControlChange {
                channel: 0,
                controller: 51,
                value: 127,
            },
        );
        assert!(!st.playing);
        assert_eq!(st.step_index, 0);

        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::ControlChange {
                channel: 0,
                controller: 54,
                value: 127,
            },
        );
        assert!(st.playing);

        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::Mmc(MmcCommand::Stop),
        );
        assert!(!st.playing);
        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::Mmc(MmcCommand::Play),
        );
        assert!(st.playing);
    }

    #[test]
    fn runtime_clock_switch_and_midi_log_work() {
        let _guard = LinkBridge::test_lock();
        let sink = Arc::new(DryRunMidiSink::new(false));
        let link = Some(Arc::new(LinkBridge::new(128.0)));
        let seq = SequencerHandle::with_clock(
            128.0,
            DrumMap::default(),
            sink,
            false,
            ClockSource::Internal,
            link,
            Some("DrumBrute-Test".to_string()),
        );

        seq.set_clock_source(ClockSource::Link).unwrap();
        let snap = seq.snapshot();
        assert_eq!(snap.clock_source, ClockSource::Link);
        assert!(snap.send_clock);

        seq.set_clock_source(ClockSource::Drumbrute).unwrap();
        let snap2 = seq.snapshot();
        assert_eq!(snap2.clock_source, ClockSource::Drumbrute);
        assert!(!snap2.send_clock);

        seq.trigger_voice("kick1", 110);
        let snap3 = seq.snapshot();
        assert!(
            snap3
                .recent_midi
                .iter()
                .any(|e| e.dir == "OUT" && e.summary.contains("kick1"))
        );
    }

    #[test]
    fn internal_clock_play_stop_leaves_link_unaffected() {
        let _guard = LinkBridge::test_lock();
        let sink = Arc::new(DryRunMidiSink::new(false));
        let link = Arc::new(LinkBridge::new(128.0));
        let disabled_link = LinkBridge::new_with_enabled(128.0, false);
        assert!(!disabled_link.is_enabled());

        let seq = SequencerHandle::with_clock(
            128.0,
            DrumMap::default(),
            sink,
            false,
            ClockSource::Internal,
            Some(link.clone()),
            None,
        );

        seq.play();
        seq.set_bpm(136.0);
        assert!(!link.is_playing());
        assert!((link.tempo() - 128.0).abs() < 0.01);

        seq.stop();
        assert!(!link.is_playing());

        // Even if Link transport is already active externally, Internal play/stop does not clobber it.
        link.set_is_playing(true);
        seq.play();
        assert!(link.is_playing());
        seq.stop();
        assert!(link.is_playing());
    }

    #[test]
    fn switching_to_link_preserves_active_link_transport() {
        let _guard = LinkBridge::test_lock();
        let sink = Arc::new(DryRunMidiSink::new(false));
        let link = Arc::new(LinkBridge::new(128.0));
        link.set_tempo(134.0);
        link.set_is_playing(true);

        let seq = SequencerHandle::with_clock(
            128.0,
            DrumMap::default(),
            sink,
            false,
            ClockSource::Internal,
            Some(link.clone()),
            None,
        );

        seq.set_clock_source(ClockSource::Link).unwrap();
        assert!(link.is_enabled());
        assert!(link.is_playing());
        let snap = seq.snapshot();
        assert_eq!(snap.clock_source, ClockSource::Link);
        assert!((snap.bpm - 134.0).abs() < 0.01);

        seq.set_clock_source(ClockSource::Internal).unwrap();
        assert!(!link.is_enabled());
        assert!(link.is_playing());
    }

    #[test]
    fn active_voices_clear_on_empty_step_and_flash_live_pads() {
        let sink = DryRunMidiSink::new(false);
        let mut st = SequencerState::new(128.0, DrumMap::default());
        let mut voices = BTreeMap::new();
        voices.insert("kick1".into(), "X...............".into());
        st.current = Pattern::from_notation("sparse", &voices, Some(16)).unwrap();
        st.playing = true;

        // Step 0 hits kick1 and reports step_index=0 (step 1) without leading by 1 step.
        st.tick_step(&sink);
        let s0 = st.snapshot("dry-run", 0, None);
        assert_eq!(s0.step_index, 0);
        assert_eq!(s0.step_in_bar, 1);
        assert_eq!(s0.active_voices, vec!["kick1".to_string()]);

        // Step 1 is a rest: active_voices clears cleanly while Roller still remembers kick1.
        st.tick_step(&sink);
        let s1 = st.snapshot("dry-run", 0, None);
        assert_eq!(s1.step_index, 1);
        assert_eq!(s1.step_in_bar, 2);
        assert!(s1.active_voices.is_empty());

        st.set_roller_cc(50);
        st.sub_tick = 0;
        assert!(st.tick_pulse(&sink));
        let roller_snap = st.snapshot("dry-run", 0, None);
        assert_eq!(roller_snap.active_voices, vec!["kick1".to_string()]);

        // Stopped live hardware pad tap transiently surfaces in active_voices.
        st.stop_playback(&sink);
        let mut tracker = MidiClockTracker::default();
        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::NoteOn {
                channel: 9,
                note: 49,
                velocity: 110,
            },
        );
        let tap_snap = st.snapshot("dry-run", 0, None);
        assert!(!tap_snap.playing);
        assert_eq!(tap_snap.active_voices, vec!["rev_cymbal".to_string()]);
    }

    #[test]
    fn send_arturia_param_sends_valid_sysex_and_rejects_disallowed() {
        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(128.0, DrumMap::default(), sink.clone(), false);

        let label = seq.send_arturia_param(0x2B, 1).unwrap();
        assert_eq!(label, "Roller MIDI Send = On");
        let events = sink.take_events();
        assert_eq!(
            events,
            vec![MidiEvent::SysEx(vec![
                0xF0, 0x00, 0x20, 0x6B, 0x7F, 0x42, 0x02, 0x00, 0x41, 0x2B, 0x01, 0xF7
            ])]
        );

        assert!(seq.send_arturia_param(0x99, 1).is_err());
        assert!(sink.take_events().is_empty());
    }

    #[test]
    fn arturia_readback_auto_syncs_drum_map_roller_cc_and_firmware() {
        let sink = DryRunMidiSink::new(false);
        let mut st = SequencerState::new(128.0, DrumMap::default());
        let mut tracker = MidiClockTracker::default();

        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::FirmwareVersion([1, 2, 1, 0]),
        );
        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::ArturiaParamReply {
                page: 0x41,
                param: 0x25,
                value: 14,
            },
        );
        apply_midi_input_msg(
            &mut st,
            &sink,
            &mut tracker,
            false,
            MidiInputMsg::ArturiaParamReply {
                page: 0x41,
                param: 0x30,
                value: 51,
            },
        );

        assert_eq!(st.hardware.firmware.as_deref(), Some("1.2.1.0"));
        assert_eq!(st.roller_cc, 14);
        assert_eq!(st.drum_map.note_for("kick1"), Some(51));
        assert_eq!(st.hardware.values.get(&0x30), Some(&51));
    }

    #[test]
    fn hardware_program_song_and_roller_tx_emit_expected_midi() {
        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(128.0, DrumMap::default(), sink.clone(), false);

        seq.send_hardware_program(2, 7).unwrap();
        seq.send_hardware_song(3).unwrap();
        assert!(seq.send_hardware_program(4, 0).is_err());
        assert!(seq.send_hardware_song(16).is_err());

        assert!(seq.toggle_roller_tx_hw());
        seq.set_roller_cc(75);

        let events = sink.take_events();
        assert_eq!(
            events,
            vec![
                MidiEvent::ControlChange {
                    channel: 9,
                    controller: 0,
                    value: 2
                },
                MidiEvent::ProgramChange {
                    channel: 9,
                    program: 7
                },
                MidiEvent::SongSelect { song: 3 },
                MidiEvent::ControlChange {
                    channel: 9,
                    controller: 9,
                    value: 75
                },
            ]
        );
    }

    #[test]
    fn polyrhythm_wraps_each_voice_independently_across_bars() {
        let sink = DryRunMidiSink::new(false);
        let mut st = SequencerState::new(128.0, DrumMap::default());
        let mut voices = BTreeMap::new();
        voices.insert("kick1".into(), "X...............".into());
        voices.insert("snare".into(), "X...............".into());
        let mut pat = Pattern::from_notation("poly", &voices, Some(16)).unwrap();
        pat.polyrhythm = true;
        pat.set_voice_last_step("kick1", 7).unwrap();
        st.current = pat;
        st.playing = true;

        let mut kick_steps = Vec::new();
        let mut snare_steps = Vec::new();
        for step in 0..22 {
            st.tick_step(&sink);
            let evs = sink.take_events();
            if evs.iter().any(|e| matches!(e, MidiEvent::NoteOn { note: 36, .. })) {
                kick_steps.push(step);
            }
            if evs.iter().any(|e| matches!(e, MidiEvent::NoteOn { note: 38, .. })) {
                snare_steps.push(step);
            }
        }
        assert_eq!(kick_steps, vec![0, 7, 14, 21]);
        assert_eq!(snare_steps, vec![0, 16]);
    }

    #[test]
    fn swing_delays_odd_steps_and_flushes_note_offs_cleanly() {
        assert_eq!(swing_delay_pulses(50, 6), 0);
        assert_eq!(swing_delay_pulses(67, 6), 2);
        assert_eq!(swing_delay_pulses(75, 6), 3);

        let sink = DryRunMidiSink::new(false);
        let mut st = SequencerState::new(128.0, DrumMap::default());
        let mut voices = BTreeMap::new();
        voices.insert("kick1".into(), "X.X.............".into());
        voices.insert("hat_closed".into(), ".x..............".into());
        let mut pat = Pattern::from_notation("swung", &voices, Some(16)).unwrap();
        pat.swing = 75;
        pat.voice_swing.insert("kick1".into(), 50);
        st.current = pat;
        st.playing = true;

        // Step 0 (even): kick1 fires on pulse 0, NoteOff on pulse 3.
        for p in 0..6 {
            st.tick_pulse(&sink);
            let evs = sink.take_events();
            if p == 0 {
                assert!(evs.iter().any(|e| matches!(e, MidiEvent::NoteOn { note: 36, .. })));
            } else if p == 3 {
                assert!(evs.iter().any(|e| matches!(e, MidiEvent::NoteOff { note: 36, .. })));
            }
        }

        // Step 1 (odd): hat_closed has 75% swing => delay = 3 pulses (matches gate_pulse!).
        // Pulses 0..=2 must NOT fire hat_closed; pulse 3 flushes first, THEN fires hat_closed (42)
        // without issuing NoteOff(42) on pulse 3.
        for p in 0..6 {
            st.tick_pulse(&sink);
            let evs = sink.take_events();
            if p < 3 {
                assert!(!evs.iter().any(|e| matches!(e, MidiEvent::NoteOn { note: 42, .. })));
            } else if p == 3 {
                assert!(evs.iter().any(|e| matches!(e, MidiEvent::NoteOn { note: 42, .. })));
                assert!(!evs.iter().any(|e| matches!(e, MidiEvent::NoteOff { note: 42, .. })));
            }
        }

        // Next step pulse 0 flushes hat_closed NoteOff cleanly before firing step 2 kick1.
        st.tick_pulse(&sink);
        let evs = sink.take_events();
        let off_pos = evs
            .iter()
            .position(|e| matches!(e, MidiEvent::NoteOff { note: 42, .. }))
            .expect("hat NoteOff");
        let kick_pos = evs
            .iter()
            .position(|e| matches!(e, MidiEvent::NoteOn { note: 36, .. }))
            .expect("kick2 NoteOn");
        assert!(off_pos < kick_pos);
    }

    #[test]
    fn time_divisions_match_24ppqn_pulse_counts() {
        let cases = [
            (TimeDivision::Eighth, 12u8, 2u8),
            (TimeDivision::EighthTriplet, 8, 3),
            (TimeDivision::Sixteenth, 6, 4),
            (TimeDivision::SixteenthTriplet, 4, 6),
            (TimeDivision::ThirtySecond, 3, 8),
        ];
        for (div, expected_pps, expected_spb) in cases {
            assert_eq!(div.pulses_per_step(), expected_pps);
            assert_eq!(div.steps_per_beat(), expected_spb);
            let sink = DryRunMidiSink::new(false);
            let mut st = SequencerState::new(128.0, DrumMap::default());
            st.current.time_division = div;
            st.playing = true;
            for _ in 0..expected_pps {
                st.tick_pulse(&sink);
            }
            assert_eq!(st.step_index, 1, "{div:?}");
            assert_eq!(st.sub_tick, 0, "{div:?}");
        }
    }

    #[test]
    fn seeded_randomness_is_reproducible_and_keeps_unused_voices_silent() {
        let run = |seed: u64, rand_pct: u8| -> Vec<(usize, u8, u8)> {
            let sink = DryRunMidiSink::new(false);
            let mut st = SequencerState::new(128.0, DrumMap::default());
            st.set_rng_seed(seed);
            let mut voices = BTreeMap::new();
            voices.insert("kick1".into(), "X...X...X...X...".into());
            voices.insert("hat_closed".into(), "x.x.x.x.x.x.x.x.".into());
            let mut pat = Pattern::from_notation("rnd", &voices, Some(16)).unwrap();
            pat.randomness = rand_pct;
            st.current = pat;
            st.playing = true;

            let mut out = Vec::new();
            for step in 0..16 {
                st.tick_step(&sink);
                for ev in sink.take_events() {
                    if let MidiEvent::NoteOn { note, velocity, .. } = ev {
                        out.push((step, note, velocity));
                    }
                }
            }
            out
        };

        // r=0 leaves pattern completely untouched.
        let clean = run(42, 0);
        assert_eq!(clean.len(), 12);
        assert!(clean.iter().all(|(_, note, _)| *note == 36 || *note == 42));

        // Same seed + r=80 reproduces identically and never triggers untracked voices (e.g. zap=52).
        let a = run(12345, 80);
        let b = run(12345, 80);
        let c = run(99999, 80);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.iter().all(|(_, note, _)| *note == 36 || *note == 42));
    }

    #[test]
    fn solo_mute_precedence_and_roller_work() {
        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(128.0, DrumMap::default(), sink.clone(), false);
        {
            let mut st = seq.state.lock().unwrap();
            st.muted.insert("kick1".into());
            st.playing = true;
        }
        // Solo kick1 overrides mute on kick1 and mutes snare/hats.
        assert!(seq.toggle_solo("kick1"));
        {
            let mut st = seq.state.lock().unwrap();
            st.tick_step(sink.as_ref());
        }
        let notes: Vec<u8> = sink
            .take_events()
            .into_iter()
            .filter_map(|e| match e {
                MidiEvent::NoteOn { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        assert_eq!(notes, vec![36]);

        // Roller also honors Solo (muted/non-solo voices suppressed).
        {
            let mut st = seq.state.lock().unwrap();
            st.roller_hits = vec![("kick1".into(), 110), ("snare".into(), 100)];
            st.roller = Some(RollerDivision::Sixteenth);
            st.sub_tick = 0;
            st.roller_pulse = 0;
            st.tick_pulse(sink.as_ref());
        }
        let roller_notes: Vec<u8> = sink
            .take_events()
            .into_iter()
            .filter_map(|e| match e {
                MidiEvent::NoteOn { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        assert_eq!(roller_notes, vec![36]);

        seq.clear_solo();
        assert!(seq.snapshot().soloed_voices.is_empty());
        seq.toggle_solo("snare");
        seq.clear_mute_solo();
        let snap = seq.snapshot();
        assert!(snap.muted_voices.is_empty());
        assert!(snap.soloed_voices.is_empty());
    }

    #[test]
    fn step_repeat_loops_bounds_and_resumes_grid_locked() {
        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(128.0, DrumMap::default(), sink.clone(), false);
        assert!(seq.set_step_repeat(Some(5)).is_err());

        {
            let mut st = seq.state.lock().unwrap();
            let mut voices = BTreeMap::new();
            voices.insert("kick1".into(), "X...............".into());
            voices.insert("snare".into(), ".X..............".into());
            voices.insert("clap".into(), "..X.............".into());
            voices.insert("zap".into(), "......X.........".into());
            st.current = Pattern::from_notation("sr", &voices, Some(16)).unwrap();
            st.playing = true;
            st.tick_step(sink.as_ref()); // plays step 0 (kick1), step_index=1
            st.tick_step(sink.as_ref()); // plays step 1 (snare), step_index=2
        }
        let _ = sink.take_events();

        // Hold 2-step repeat anchored at last_played_step (1) -> loops steps 1, 2, 1, 2.
        assert_eq!(seq.set_step_repeat(Some(2)).unwrap(), Some(2));
        let mut played_steps = Vec::new();
        for _ in 0..4 {
            let mut st = seq.state.lock().unwrap();
            st.tick_step(sink.as_ref());
            played_steps.push(st.last_played_step.unwrap());
        }
        assert_eq!(played_steps, vec![1, 2, 1, 2]);

        // Underlying step_index stayed grid-locked (2 + 4 = 6). Release resumes at step 6 (zap)!
        assert_eq!(seq.set_step_repeat(None).unwrap(), None);
        let _ = sink.take_events();
        {
            let mut st = seq.state.lock().unwrap();
            st.tick_step(sink.as_ref());
            assert_eq!(st.last_played_step, Some(6));
        }
        let resumed = sink.take_events();
        assert!(resumed.iter().any(|e| matches!(e, MidiEvent::NoteOn { note: 52, .. })));
    }

    #[test]
    fn tap_tempo_honors_window_and_resets_stale_taps() {
        let mut st = SequencerState::new(120.0, DrumMap::default());
        let t0 = Instant::now();
        // Default 4-tap window: first tap doesn't change BPM yet.
        assert_eq!(st.tap_tempo_at(t0), None);
        // 500ms intervals => 120.0 BPM; test 400ms => 150.0 BPM.
        assert_eq!(st.tap_tempo_at(t0 + Duration::from_millis(400)), Some(150.0));
        assert_eq!(st.tap_tempo_at(t0 + Duration::from_millis(800)), Some(150.0));

        // Hardware 0x4112 = 2 taps window uses only the last 2 taps.
        st.apply_hardware_param_value(0x12, 2);
        // 600ms after previous tap => 100.0 BPM immediately over last 2 taps.
        assert_eq!(st.tap_tempo_at(t0 + Duration::from_millis(1400)), Some(100.0));

        // Stale gap (>2.5s) resets tap history so single new tap returns None.
        assert_eq!(st.tap_tempo_at(t0 + Duration::from_millis(5000)), None);
    }

    #[test]
    fn pause_continue_and_mmc_pause_preserve_position() {
        let sink = Arc::new(DryRunMidiSink::new(true));
        let seq = SequencerHandle::new(128.0, DrumMap::default(), sink.clone(), true);
        seq.play();
        let _ = sink.take_events();

        {
            let mut st = seq.state.lock().unwrap();
            for _ in 0..10 {
                st.tick_pulse(sink.as_ref());
            }
            assert_eq!(st.step_index, 2);
            assert_eq!(st.sub_tick, 4);
        }
        let _ = sink.take_events();

        // Pause keeps step_index=2, sub_tick=4, sets paused=true, sends Stop (0xFC).
        seq.pause();
        let snap = seq.snapshot();
        assert!(!snap.playing);
        assert!(snap.paused);
        assert_eq!(snap.step_index, 1);
        assert_eq!(seq.state.lock().unwrap().step_index, 2);
        assert!(sink.take_events().contains(&MidiEvent::Stop));

        // Resume via pause() toggle or play() sends Continue (0xFB) without rewinding.
        seq.pause();
        let snap2 = seq.snapshot();
        assert!(snap2.playing);
        assert!(!snap2.paused);
        assert_eq!(snap2.step_index, 1);
        assert_eq!(seq.state.lock().unwrap().step_index, 2);
        assert_eq!(seq.state.lock().unwrap().sub_tick, 4);
        assert!(sink.take_events().contains(&MidiEvent::Continue));

        // Incoming MMC Pause (06 09) pauses in place; incoming 0xFB resumes in DrumBrute clock mode.
        let mut tracker = MidiClockTracker::default();
        {
            let mut st = seq.state.lock().unwrap();
            apply_midi_input_msg(
                &mut st,
                sink.as_ref(),
                &mut tracker,
                false,
                MidiInputMsg::Mmc(MmcCommand::Pause),
            );
            assert!(!st.playing);
            assert!(st.paused);
            assert_eq!(st.step_index, 2);

            apply_midi_input_msg(
                &mut st,
                sink.as_ref(),
                &mut tracker,
                true,
                MidiInputMsg::Clock(MidiClockMsg::Continue),
            );
            assert!(st.playing);
            assert!(!st.paused);
        }

        // Stop rewinds to 0 and clears paused.
        seq.stop();
        let snap3 = seq.snapshot();
        assert!(!snap3.playing);
        assert!(!snap3.paused);
        assert_eq!(snap3.step_index, 0);
    }

    #[test]
    fn accent_paint_copy_bar_and_erase_voice_work() {
        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(128.0, DrumMap::default(), sink, false);
        seq.send_arturia_param(0x20, 125).unwrap();
        assert!(seq.toggle_accent_paint());

        // Accent paint toggles step between Accent (125 from 0x4120) and normal (90).
        seq.toggle_step("clap", 2);
        assert_eq!(seq.state.lock().unwrap().current.tracks["clap"][2], 125);
        seq.toggle_step("clap", 2);
        assert_eq!(seq.state.lock().unwrap().current.tracks["clap"][2], 90);

        // Copy Bar 1 -> Bar 2 expands to 32 steps and copies clap[2] -> clap[18].
        seq.copy_bar(0, 1).unwrap();
        let snap = seq.snapshot();
        assert_eq!(snap.pattern_steps, 32);
        assert_eq!(seq.state.lock().unwrap().current.tracks["clap"][18], 90);

        assert!(seq.clear_voice("clap"));
        assert!(!seq.snapshot().pattern_notation.contains_key("clap"));
    }

    #[test]
    fn active_song_advances_on_bar_boundaries_loop_and_oneshot() {
        let uniq = format!(
            "drumbrute_test_song_{}_{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(uniq);
        let mut store = PatternStore::load(path.clone()).unwrap();

        let mut va = BTreeMap::new();
        va.insert("kick1".into(), "X...X...X...X...".into());
        let pa = Pattern::from_notation("intro", &va, Some(16)).unwrap();
        store.save(SavedPattern::from_pattern("intro", &pa, None)).unwrap();

        let mut vb = BTreeMap::new();
        vb.insert("snare".into(), "....X.......X...".into());
        let pb = Pattern::from_notation("drop", &vb, Some(16)).unwrap();
        store.save(SavedPattern::from_pattern("drop", &pb, None)).unwrap();

        // 1. Looping song: intro (2 bars) -> drop (1 bar) -> loops back to intro.
        let loop_song = Song {
            name: "loop_set".into(),
            steps: vec![
                crate::drumbrute::SongStep { pattern: "intro".into(), bars: 2 },
                crate::drumbrute::SongStep { pattern: "drop".into(), bars: 1 },
            ],
            loop_song: true,
        };
        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(128.0, DrumMap::default(), sink.clone(), false);
        seq.start_song(&loop_song, &store).unwrap();
        assert_eq!(seq.snapshot().pattern_name, "intro");

        {
            let mut st = seq.state.lock().unwrap();
            for _ in 0..32 {
                st.tick_step(sink.as_ref());
            }
            assert_eq!(st.current.name, "intro");
            // Bar 3 step 0 switches to drop (1 bar).
            st.tick_step(sink.as_ref());
            assert_eq!(st.current.name, "drop");
            for _ in 1..16 {
                st.tick_step(sink.as_ref());
            }
            // Bar 4 step 0 loops back to intro.
            st.tick_step(sink.as_ref());
            assert_eq!(st.current.name, "intro");
            assert_eq!(st.active_song.as_ref().unwrap().current_index, 0);
        }

        // 2. One-shot song: intro (1 bar) -> drop (1 bar) -> finishes cleanly.
        let oneshot = Song {
            name: "once".into(),
            steps: vec![
                crate::drumbrute::SongStep { pattern: "intro".into(), bars: 1 },
                crate::drumbrute::SongStep { pattern: "drop".into(), bars: 1 },
            ],
            loop_song: false,
        };
        seq.start_song(&oneshot, &store).unwrap();
        {
            let mut st = seq.state.lock().unwrap();
            for _ in 0..16 {
                st.tick_step(sink.as_ref());
            }
            st.tick_step(sink.as_ref());
            assert_eq!(st.current.name, "drop");
            for _ in 1..16 {
                st.tick_step(sink.as_ref());
            }
            st.tick_step(sink.as_ref());
            assert!(st.active_song.is_none());
            assert_eq!(st.current.name, "drop");
        }

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn audio_hit_stream_tracks_seq_swung_roller_pad_and_metro_monotonically() {
        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(128.0, DrumMap::default(), sink.clone(), false);

        {
            let mut st = seq.state.lock().unwrap();
            let mut v = BTreeMap::new();
            v.insert("kick1".into(), "X...............".into());
            v.insert("hat_closed".into(), ".x..............".into());
            st.current = Pattern::from_notation("hit_test", &v, Some(16)).unwrap();
            st.current.swing = 67; // swing_delay_pulses(67, 6) == 2 pulses on odd steps
            st.playing = true;

            // Step 0, pulse 0 -> metro downbeat (vel 127) + kick1 (vel 120, source "seq").
            st.tick_pulse(sink.as_ref());
            let snap0 = st.snapshot("dry-run", 0, None);
            assert!(
                snap0
                    .recent_hits
                    .iter()
                    .any(|h| h.source == "metro" && h.voice == "metro" && h.velocity == 127)
            );
            assert!(
                snap0
                    .recent_hits
                    .iter()
                    .any(|h| h.source == "seq" && h.voice == "kick1" && h.velocity == 120)
            );

            // Finish step 0 (pulses 1..5).
            for _ in 1..6 {
                st.tick_pulse(sink.as_ref());
            }

            // Step 1 pulse 0 -> hat_closed is odd step, delayed by 2 pulses (not fired yet).
            let before_odd_step = st.hit_seq;
            st.tick_pulse(sink.as_ref());
            assert_eq!(st.hit_seq, before_odd_step);

            // Pulse 1 -> still waiting; pulse 2 -> swung hat_closed fires!
            st.tick_pulse(sink.as_ref());
            assert_eq!(st.hit_seq, before_odd_step);
            st.tick_pulse(sink.as_ref());
            assert!(
                st.recent_hits
                    .iter()
                    .any(|h| h.seq > before_odd_step && h.source == "seq" && h.voice == "hat_closed")
            );

            // Advance to step 4 (beat 2) -> metro beat vel == 85.
            for _ in 3..6 {
                st.tick_pulse(sink.as_ref());
            }
            for _ in 0..12 {
                st.tick_pulse(sink.as_ref());
            }
            st.tick_pulse(sink.as_ref());
            assert!(
                st.recent_hits
                    .iter()
                    .any(|h| h.source == "metro" && h.voice == "metro" && h.velocity == 85)
            );

            // Roller repeats on 1/32 (every 3 pulses).
            let pre_roller = st.hit_seq;
            st.set_roller_cc(100);
            st.sub_tick = 1;
            st.tick_pulse(sink.as_ref());
            assert!(
                st.recent_hits
                    .iter()
                    .any(|h| h.seq > pre_roller && h.source == "roller")
            );
            st.set_roller_cc(0);
        }

        // Pad trigger and incoming MIDI NoteOn.
        seq.trigger_voice("snare", 104);
        let snap_pad = seq.snapshot();
        let last_pad = snap_pad.recent_hits.last().unwrap();
        assert_eq!(last_pad.source, "pad");
        assert_eq!(last_pad.voice, "snare");
        assert_eq!(last_pad.velocity, 104);

        {
            let mut st = seq.state.lock().unwrap();
            let mut tracker = MidiClockTracker::default();
            let prev_seq = st.hit_seq;
            apply_midi_input_msg(
                &mut st,
                sink.as_ref(),
                &mut tracker,
                false,
                MidiInputMsg::NoteOn {
                    channel: 9,
                    note: 52,
                    velocity: 111,
                },
            );
            assert!(st.hit_seq > prev_seq);
            let last_midi = st.recent_hits.back().unwrap();
            assert_eq!(last_midi.source, "midi_in");
            assert_eq!(last_midi.voice, "zap");
            assert_eq!(last_midi.velocity, 111);

            // Verify strictly monotonic sequence IDs across buffered hits.
            let seqs: Vec<u64> = st.recent_hits.iter().map(|h| h.seq).collect();
            assert!(seqs.windows(2).all(|w| w[0] < w[1]));

            // Ring buffer caps at MAX_AUDIO_HITS after >50 hits, and stop preserves monotonic hit_seq.
            for i in 0..55 {
                st.record_audio_hit("clap", 90 + (i % 20) as u8, "pad");
            }
            assert_eq!(st.recent_hits.len(), MAX_AUDIO_HITS);
            let peak_seq = st.hit_seq;
            st.stop_playback(sink.as_ref());
            assert!(st.recent_hits.is_empty());
            assert_eq!(st.hit_seq, peak_seq);
            st.record_audio_hit("kick1", 100, "pad");
            assert_eq!(st.hit_seq, peak_seq + 1);
        }
    }
}
