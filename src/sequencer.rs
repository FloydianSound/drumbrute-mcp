use crate::drumbrute::{DrumMap, Pattern, PatternMode, TransitionMode};
use crate::link::LinkBridge;
use crate::midi::{MidiClockMsg, MidiClockTracker, MidiInputMsg, MidiSink, MmcCommand};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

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
    pub pattern_name: String,
    pub pattern_steps: usize,
    pub pattern_notation: BTreeMap<String, String>,
    pub has_previous: bool,
    pub queued_pattern: Option<String>,
    pub queued_transition: Option<TransitionMode>,
    pub muted_voices: Vec<String>,
    pub midi_port: String,
    pub clock_source: ClockSource,
    pub link_peers: u64,
    pub midi_in_port: Option<String>,
}

pub struct SequencerState {
    pub playing: bool,
    pub recording: bool,
    pub roller: Option<RollerDivision>,
    pub bpm: f64,
    pub step_index: usize,
    pub sub_tick: u8,
    pub bar_count: u64,
    pub current: Pattern,
    pub previous: Option<Pattern>,
    pub queued: Option<QueuedTransition>,
    pub muted: HashSet<String>,
    pub drum_map: DrumMap,
    pub pending_nudge_ms: i64,
    active_notes: Vec<(u8, u8)>,
    last_step_hits: Vec<(String, u8)>,
    roller_hits: Vec<(String, u8)>,
    roller_pulse: u32,
}

impl SequencerState {
    pub fn new(bpm: f64, drum_map: DrumMap) -> Self {
        Self {
            playing: false,
            recording: false,
            roller: None,
            bpm: bpm.clamp(40.0, 240.0),
            step_index: 0,
            sub_tick: 0,
            bar_count: 0,
            current: Pattern::default(),
            previous: None,
            queued: None,
            muted: HashSet::new(),
            drum_map,
            pending_nudge_ms: 0,
            active_notes: Vec::new(),
            last_step_hits: Vec::new(),
            roller_hits: Vec::new(),
            roller_pulse: 0,
        }
    }

    pub fn snapshot(
        &self,
        midi_port: &str,
        clock_source: ClockSource,
        link_peers: u64,
        midi_in_port: Option<&str>,
    ) -> SequencerSnapshot {
        let mut muted_voices: Vec<String> = self.muted.iter().cloned().collect();
        muted_voices.sort();
        SequencerSnapshot {
            playing: self.playing,
            recording: self.recording,
            roller_division: self.roller,
            bpm: self.bpm,
            bar: self.bar_count + 1,
            step_in_bar: (self.step_index % 16) + 1,
            pattern_name: self.current.name.clone(),
            pattern_steps: self.current.steps,
            pattern_notation: self.current.to_notation(),
            has_previous: self.previous.is_some(),
            queued_pattern: self.queued.as_ref().map(|q| q.target.name.clone()),
            queued_transition: self.queued.as_ref().map(|q| q.mode),
            muted_voices,
            midi_port: midi_port.to_string(),
            clock_source,
            link_peers,
            midi_in_port: midi_in_port.map(str::to_string),
        }
    }

    /// Start playback from bar 1, step 1 (idempotent while playing).
    pub fn start_playback(&mut self) -> bool {
        if self.playing {
            return false;
        }
        self.playing = true;
        self.step_index = 0;
        self.sub_tick = 0;
        self.bar_count = 0;
        true
    }

    /// Stop playback and rewind back to bar 1, step 1.
    pub fn stop_playback(&mut self, sink: &dyn MidiSink) -> bool {
        let changed = self.playing || self.step_index > 0 || self.bar_count > 0;
        self.playing = false;
        self.step_index = 0;
        self.sub_tick = 0;
        self.bar_count = 0;
        self.roller = None;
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
    pub fn tick_pulse(&mut self, sink: &dyn MidiSink) {
        if let Some(div) = self.roller {
            if self.sub_tick == 0 {
                self.begin_step();
                self.finish_step();
            }
            let period = div.pulses();
            let phase = self.roller_pulse % period;
            if phase == 0 {
                self.flush_note_offs(sink);
                let ch = self.drum_map.channel;
                for (voice, vel) in &self.roller_hits {
                    if !self.muted.contains(voice)
                        && let Some(note) = self.drum_map.note_for(voice)
                    {
                        sink.send_note_on(ch, note, *vel);
                        self.active_notes.push((ch, note));
                    }
                }
            } else if phase == (period / 2).max(1) {
                self.flush_note_offs(sink);
            }
            self.roller_pulse = self.roller_pulse.wrapping_add(1);
            self.sub_tick = (self.sub_tick + 1) % 6;
            return;
        }

        if self.sub_tick == 0 {
            self.tick_step(sink);
        } else if self.sub_tick == 3 {
            self.flush_note_offs(sink);
        }
        self.sub_tick = (self.sub_tick + 1) % 6;
    }

    /// Update the active Roller division from an incoming DrumBrute CC 9 value.
    pub fn set_roller_cc(&mut self, value: u8) {
        let next = RollerDivision::from_cc_value(value);
        if self.roller.is_none() && next.is_some() {
            self.roller_pulse = 0;
            self.roller_hits = if self.last_step_hits.is_empty() {
                vec![("snare".to_string(), 100)]
            } else {
                self.last_step_hits.clone()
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

        let hits: Vec<(String, u8)> = self
            .current
            .hits_at(self.step_index, &self.muted)
            .into_iter()
            .map(|(v, vel)| (v.to_string(), vel))
            .collect();
        if !hits.is_empty() {
            self.last_step_hits = hits.clone();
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
    pub send_clock: bool,
    pub clock_source: ClockSource,
    pub link: Option<Arc<LinkBridge>>,
    pub midi_in_port: Option<String>,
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
        Self {
            state: Arc::new(Mutex::new(SequencerState::new(bpm, drum_map))),
            sink,
            send_clock,
            clock_source,
            link,
            midi_in_port,
        }
    }

    pub fn snapshot(&self) -> SequencerSnapshot {
        let peers = self.link.as_ref().map(|l| l.peers()).unwrap_or(0);
        self.state.lock().unwrap().snapshot(
            self.sink.port_name(),
            self.clock_source,
            peers,
            self.midi_in_port.as_deref(),
        )
    }

    pub fn play(&self) {
        self.play_local(true);
    }

    pub fn stop(&self) {
        self.stop_local(true);
    }

    fn play_local(&self, push_link: bool) {
        let mut st = self.state.lock().unwrap();
        if st.start_playback() && self.send_clock && self.clock_source == ClockSource::Internal {
            self.sink.send_start();
        }
        drop(st);
        if push_link && let Some(link) = &self.link {
            link.set_is_playing(true);
        }
    }

    fn stop_local(&self, push_link: bool) {
        let mut st = self.state.lock().unwrap();
        if st.stop_playback(self.sink.as_ref()) && self.send_clock {
            self.sink.send_stop();
        }
        drop(st);
        if push_link && let Some(link) = &self.link {
            link.set_is_playing(false);
        }
    }

    pub fn toggle_recording(&self) -> bool {
        let mut st = self.state.lock().unwrap();
        st.recording = !st.recording;
        st.recording
    }

    pub fn set_bpm(&self, bpm: f64) -> f64 {
        let clamped = bpm.clamp(40.0, 240.0);
        {
            let mut st = self.state.lock().unwrap();
            st.bpm = clamped;
        }
        if self.clock_source == ClockSource::Link
            && let Some(link) = &self.link
        {
            link.set_tempo(clamped);
        }
        clamped
    }

    pub fn nudge_ms(&self, delta_ms: i64) {
        let mut st = self.state.lock().unwrap();
        st.pending_nudge_ms = (st.pending_nudge_ms + delta_ms).clamp(-250, 250);
    }

    /// Spawn the real-time sequencer background thread (and input listener when needed).
    pub fn spawn_loop(
        &self,
        input_rx: Option<mpsc::Receiver<MidiInputMsg>>,
    ) -> std::thread::JoinHandle<()> {
        let handle = self.clone();
        std::thread::spawn(move || match handle.clock_source {
            ClockSource::Internal => {
                if let Some(rx) = input_rx {
                    spawn_input_listener(handle.clone(), rx);
                }
                run_internal_loop(&handle);
            }
            ClockSource::Link => {
                if let Some(rx) = input_rx {
                    spawn_input_listener(handle.clone(), rx);
                }
                if let Some(link) = handle.link.clone() {
                    run_link_loop(&handle, &link);
                } else {
                    run_internal_loop(&handle);
                }
            }
            ClockSource::Drumbrute => {
                if let Some(rx) = input_rx {
                    run_drumbrute_loop(&handle, handle.link.as_deref(), rx);
                } else {
                    run_internal_loop(&handle);
                }
            }
        })
    }
}

fn spawn_input_listener(handle: SequencerHandle, rx: mpsc::Receiver<MidiInputMsg>) {
    std::thread::spawn(move || {
        let mut tracker = MidiClockTracker::default();
        while let Ok(msg) = rx.recv() {
            match msg {
                MidiInputMsg::Mmc(MmcCommand::Play)
                | MidiInputMsg::ControlChange {
                    channel: 0,
                    controller: 54,
                    value: 64..=127,
                } => handle.play(),
                MidiInputMsg::Mmc(MmcCommand::Stop)
                | MidiInputMsg::ControlChange {
                    channel: 0,
                    controller: 51,
                    value: 64..=127,
                } => handle.stop(),
                other => {
                    let mut st = handle.state.lock().unwrap();
                    apply_midi_input_msg(&mut st, handle.sink.as_ref(), &mut tracker, false, other);
                }
            }
        }
    });
}

fn run_internal_loop(handle: &SequencerHandle) {
    let mut next_tick = Instant::now();
    loop {
        let (playing, bpm, nudge_ms) = {
            let mut st = handle.state.lock().unwrap();
            let nudge = std::mem::take(&mut st.pending_nudge_ms);
            (st.playing, st.bpm, nudge)
        };

        let pulse_secs = 60.0 / (bpm * 24.0);
        let pulse_dur = Duration::from_secs_f64(pulse_secs);

        if playing {
            if handle.send_clock {
                handle.sink.send_clock();
            }
            let mut st = handle.state.lock().unwrap();
            st.tick_pulse(handle.sink.as_ref());
        } else {
            handle.state.lock().unwrap().sub_tick = 0;
            next_tick = Instant::now();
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
}

fn run_link_loop(handle: &SequencerHandle, link: &LinkBridge) {
    let mut was_playing = false;
    let mut last_link_playing = link.is_playing();
    let mut next_pulse_index: i64 = 0;
    let mut nudge_offset_us: i64 = 0;

    loop {
        let link_playing = link.is_playing();
        if link_playing != last_link_playing {
            last_link_playing = link_playing;
            if link_playing {
                handle.play_local(false);
            } else {
                handle.stop_local(false);
            }
        }

        let (playing, nudge_ms) = {
            let mut st = handle.state.lock().unwrap();
            let nudge = std::mem::take(&mut st.pending_nudge_ms);
            (st.playing, nudge)
        };
        nudge_offset_us = (nudge_offset_us + nudge_ms * 1000).clamp(-250_000, 250_000);

        if !playing {
            was_playing = false;
            let tempo = link.tempo();
            handle.state.lock().unwrap().bpm = tempo.clamp(40.0, 240.0);
            std::thread::sleep(Duration::from_millis(25));
            continue;
        }

        let now_micros = link.clock_micros();
        if !was_playing {
            was_playing = true;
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
            if handle.send_clock {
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

        if handle.send_clock {
            handle.sink.send_clock();
        }

        let sub = next_pulse_index.rem_euclid(6) as u8;
        let (_, tempo) = link.beat_and_tempo(now_micros);
        {
            let mut st = handle.state.lock().unwrap();
            if sub == 0 {
                st.bpm = tempo.clamp(40.0, 240.0);
            }
            st.sub_tick = sub;
            st.tick_pulse(handle.sink.as_ref());
        }

        next_pulse_index += 1;
    }
}

/// Process an incoming hardware MIDI event (NoteOn overdub, Roller CC 9, MMC Record, and optional Clock).
/// Returns `Some(bpm)` when a fresh smoothed BPM estimate is computed in clock-following mode.
pub fn apply_midi_input_msg(
    st: &mut SequencerState,
    sink: &dyn MidiSink,
    tracker: &mut MidiClockTracker,
    follow_clock: bool,
    msg: MidiInputMsg,
) -> Option<f64> {
    match msg {
        MidiInputMsg::Clock(clock) if follow_clock => match clock {
            MidiClockMsg::Start => {
                st.start_playback();
                None
            }
            MidiClockMsg::Continue => {
                st.playing = true;
                None
            }
            MidiClockMsg::Stop => {
                st.stop_playback(sink);
                None
            }
            MidiClockMsg::Pulse(ts) => {
                let new_bpm = tracker.on_pulse(ts);
                if let Some(bpm) = new_bpm {
                    st.bpm = bpm;
                }
                if st.playing {
                    st.tick_pulse(sink);
                }
                new_bpm
            }
        },
        MidiInputMsg::Clock(_) => None,
        MidiInputMsg::Mmc(cmd) => {
            match cmd {
                MmcCommand::RecordStart => st.recording = true,
                MmcCommand::RecordExit => st.recording = false,
                MmcCommand::Play if !follow_clock => {
                    st.start_playback();
                }
                MmcCommand::Stop if !follow_clock => {
                    st.stop_playback(sink);
                }
                MmcCommand::Play | MmcCommand::Stop | MmcCommand::Pause => {}
            }
            None
        }
        MidiInputMsg::ControlChange {
            channel,
            controller,
            value,
        } => {
            if channel == st.drum_map.channel && controller == 9 {
                st.set_roller_cc(value);
            } else if !follow_clock && channel == 0 && value >= 64 {
                match controller {
                    54 => {
                        st.start_playback();
                    }
                    51 => {
                        st.stop_playback(sink);
                    }
                    _ => {}
                }
            }
            None
        }
        MidiInputMsg::NoteOn {
            channel,
            note,
            velocity,
        } => {
            st.record_live_note(channel, note, velocity);
            None
        }
    }
}

fn run_drumbrute_loop(
    handle: &SequencerHandle,
    link: Option<&LinkBridge>,
    rx: mpsc::Receiver<MidiInputMsg>,
) {
    let mut tracker = MidiClockTracker::default();
    let mut last_link_push = Instant::now() - Duration::from_secs(1);
    let mut last_pushed_bpm = 0.0_f64;
    let mut was_playing = false;

    loop {
        let msg = match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(m) => m,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };

        let (playing, new_bpm) = {
            let mut st = handle.state.lock().unwrap();
            let bpm = apply_midi_input_msg(&mut st, handle.sink.as_ref(), &mut tracker, true, msg);
            (st.playing, bpm)
        };

        if let Some(link) = link {
            if playing != was_playing {
                was_playing = playing;
                link.set_is_playing(playing);
            }
            if let Some(bpm) = new_bpm {
                let elapsed = last_link_push.elapsed();
                let delta = (bpm - last_pushed_bpm).abs();
                if elapsed >= Duration::from_millis(45) && (delta >= 0.05 || elapsed >= Duration::from_millis(250)) {
                    link.set_tempo(bpm);
                    last_pushed_bpm = bpm;
                    last_link_push = Instant::now();
                }
            }
        }
    }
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
}
