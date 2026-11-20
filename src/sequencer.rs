use crate::drumbrute::{DrumMap, Pattern, PatternMode, TransitionMode};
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
const LIVE_FLASH_WINDOW: Duration = Duration::from_millis(120);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MidiLogEntry {
    pub dir: String,
    pub step: String,
    pub summary: String,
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
    pub recording: bool,
    pub roller_division: Option<RollerDivision>,
    pub bpm: f64,
    pub bar: u64,
    pub step_in_bar: usize,
    pub step_index: usize,
    pub pattern_name: String,
    pub pattern_steps: usize,
    pub pattern_notation: BTreeMap<String, String>,
    pub has_previous: bool,
    pub queued_pattern: Option<String>,
    pub queued_transition: Option<TransitionMode>,
    pub muted_voices: Vec<String>,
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
}

pub struct SequencerState {
    pub playing: bool,
    pub recording: bool,
    pub roller: Option<RollerDivision>,
    pub roller_cc: u8,
    pub roller_tx_hw: bool,
    pub clock_source: ClockSource,
    pub send_clock: bool,
    pub bpm: f64,
    pub step_index: usize,
    pub sub_tick: u8,
    pub bar_count: u64,
    pub current: Pattern,
    pub previous: Option<Pattern>,
    pub queued: Option<QueuedTransition>,
    pub muted: HashSet<String>,
    pub drum_map: DrumMap,
    pub hardware: HardwareConfig,
    pub pending_nudge_ms: i64,
    active_notes: Vec<(u8, u8)>,
    last_played_step: Option<usize>,
    current_step_hits: Vec<(String, u8)>,
    last_nonempty_hits: Vec<(String, u8)>,
    live_flash_hits: Vec<(String, Instant)>,
    roller_hits: Vec<(String, u8)>,
    roller_pulse: u32,
    recent_midi: VecDeque<MidiLogEntry>,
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
            recording: false,
            roller: None,
            roller_cc: 9,
            roller_tx_hw: false,
            clock_source,
            send_clock,
            bpm: bpm.clamp(40.0, 240.0),
            step_index: 0,
            sub_tick: 0,
            bar_count: 0,
            current: Pattern::default(),
            previous: None,
            queued: None,
            muted: HashSet::new(),
            drum_map,
            hardware: HardwareConfig::default(),
            pending_nudge_ms: 0,
            active_notes: Vec::new(),
            last_played_step: None,
            current_step_hits: Vec::new(),
            last_nonempty_hits: Vec::new(),
            live_flash_hits: Vec::new(),
            roller_hits: Vec::new(),
            roller_pulse: 0,
            recent_midi: VecDeque::with_capacity(MAX_MIDI_LOG),
        }
    }

    pub fn record_live_flash(&mut self, voice: &str) {
        let now = Instant::now();
        self.live_flash_hits
            .retain(|(v, ts)| v != voice && now.duration_since(*ts) < LIVE_FLASH_WINDOW);
        self.live_flash_hits.push((voice.to_string(), now));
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
        let display_step = if self.playing {
            self.last_played_step.unwrap_or(self.step_index)
        } else {
            self.step_index
        } % self.current.steps.max(1);
        SequencerSnapshot {
            playing: self.playing,
            recording: self.recording,
            roller_division: self.roller,
            bpm: self.bpm,
            bar: self.bar_count + 1,
            step_in_bar: (display_step % 16) + 1,
            step_index: display_step,
            pattern_name: self.current.name.clone(),
            pattern_steps: self.current.steps,
            pattern_notation: self.current.to_notation(),
            has_previous: self.previous.is_some(),
            queued_pattern: self.queued.as_ref().map(|q| q.target.name.clone()),
            queued_transition: self.queued.as_ref().map(|q| q.mode),
            muted_voices,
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
        }
    }

    /// Start playback from bar 1, step 1 (idempotent while playing).
    pub fn start_playback(&mut self) -> bool {
        if self.playing {
            return false;
        }
        self.playing = true;
        self.step_index = 0;
        self.last_played_step = None;
        self.sub_tick = 0;
        self.bar_count = 0;
        true
    }

    /// Stop playback and rewind back to bar 1, step 1.
    pub fn stop_playback(&mut self, sink: &dyn MidiSink) -> bool {
        let changed = self.playing || self.step_index > 0 || self.bar_count > 0;
        self.playing = false;
        self.step_index = 0;
        self.last_played_step = None;
        self.sub_tick = 0;
        self.bar_count = 0;
        self.roller = None;
        self.current_step_hits.clear();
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
        let step_in_bar = self.step_index % 16;
        if step_in_bar == 0 {
            if self.step_index > 0 {
                self.bar_count += 1;
            }
            self.advance_bar_transition();
        }
    }

    fn finish_step(&mut self) {
        self.step_index = (self.step_index + 1) % self.current.steps.max(16);
    }

    /// Advance one 24-PPQN pulse, triggering steps or quantized Roller stutters.
    /// Returns `true` when visible UI state changed (step tick or Roller hit/release).
    pub fn tick_pulse(&mut self, sink: &dyn MidiSink) -> bool {
        if let Some(div) = self.roller {
            let mut notify = false;
            if self.sub_tick == 0 {
                self.begin_step();
                self.last_played_step = Some(self.step_index % self.current.steps.max(1));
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
                    if !self.muted.contains(voice)
                        && let Some(note) = self.drum_map.note_for(voice)
                    {
                        sink.send_note_on(ch, note, *vel);
                        self.active_notes.push((ch, note));
                        active.push((voice.clone(), *vel));
                    }
                }
                self.current_step_hits = active;
                notify = true;
            } else if phase == (period / 2).max(1) {
                self.flush_note_offs(sink);
                self.current_step_hits.clear();
                notify = true;
            }
            self.roller_pulse = self.roller_pulse.wrapping_add(1);
            self.sub_tick = (self.sub_tick + 1) % 6;
            return notify;
        }

        let mut notify = false;
        if self.sub_tick == 0 {
            self.tick_step(sink);
            notify = true;
        } else if self.sub_tick == 3 {
            self.flush_note_offs(sink);
        }
        self.sub_tick = (self.sub_tick + 1) % 6;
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
        let target_step = if self.playing && matches!(self.sub_tick, 1 | 2) {
            (self.step_index + steps - 1) % steps
        } else {
            self.step_index % steps
        };
        self.current.record_hit(&voice, target_step, velocity);
        Some((voice, target_step))
    }

    /// Advance one 16th-note step, firing MIDI NoteOn events and handling bar transitions.
    pub fn tick_step(&mut self, sink: &dyn MidiSink) {
        self.flush_note_offs(sink);
        self.begin_step();
        self.last_played_step = Some(self.step_index % self.current.steps.max(1));

        let hits: Vec<(String, u8)> = self
            .current
            .hits_at(self.step_index, &self.muted)
            .into_iter()
            .map(|(v, vel)| (v.to_string(), vel))
            .collect();
        self.current_step_hits = hits.clone();
        if !hits.is_empty() {
            self.last_nonempty_hits = hits.clone();
        }
        let ch = self.drum_map.channel;
        for (voice, vel) in &hits {
            if let Some(note) = self.drum_map.note_for(voice) {
                sink.send_note_on(ch, note, *vel);
                self.active_notes.push((ch, note));
            }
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

    fn play_local(&self, push_link: bool) {
        let active_clock = {
            let mut st = self.state.lock().unwrap();
            if st.start_playback() {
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
                st.push_midi_log("OUT", format!("Pad {voice} (#{note} vel {vel})"));
            }
        }
        self.notify_state();
    }

    pub fn toggle_step(&self, voice: &str, step_idx: usize) {
        {
            let mut st = self.state.lock().unwrap();
            st.current.toggle_step(voice, step_idx);
            let step_num = (step_idx % st.current.steps.max(1)) + 1;
            st.push_midi_log("UI", format!("Step {step_num} {voice}"));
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
            st.push_midi_log("UI", format!("Length -> {steps} steps"));
        }
        self.notify_state();
        Ok(())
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
                    handle.state.lock().unwrap().sub_tick = 0;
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
                    } else {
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
                    let (beat, tempo) = link.beat_and_tempo(now_micros);
                    let next_step = (beat * 4.0).ceil() as i64;
                    next_pulse_index = next_step * 6;
                    {
                        let mut st = handle.state.lock().unwrap();
                        let steps = st.current.steps.max(16) as i64;
                        if st.step_index == 0 && st.bar_count == 0 {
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
                    let (beat, _) = link.beat_and_tempo(now_micros);
                    next_pulse_index = ((beat * 4.0).ceil() as i64) * 6;
                    continue;
                }

                if send_clock {
                    handle.sink.send_clock();
                }

                let sub = next_pulse_index.rem_euclid(6) as u8;
                let (_, tempo) = link.beat_and_tempo(now_micros);
                let ticked = {
                    let mut st = handle.state.lock().unwrap();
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
                st.playing = true;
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
                    st.start_playback();
                    st.push_midi_log("IN", "MMC Play (06 02)");
                }
                MmcCommand::Stop if !follow_clock => {
                    st.stop_playback(sink);
                    st.push_midi_log("IN", "MMC Stop (06 01)");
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
}
