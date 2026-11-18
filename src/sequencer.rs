use crate::drumbrute::{DrumMap, Pattern, PatternMode, TransitionMode};
use crate::link::LinkBridge;
use crate::midi::{MidiClockMsg, MidiClockTracker, MidiSink};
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
    pub bpm: f64,
    pub step_index: usize,
    pub bar_count: u64,
    pub current: Pattern,
    pub previous: Option<Pattern>,
    pub queued: Option<QueuedTransition>,
    pub muted: HashSet<String>,
    pub drum_map: DrumMap,
    pub pending_nudge_ms: i64,
    active_notes: Vec<(u8, u8)>,
}

impl SequencerState {
    pub fn new(bpm: f64, drum_map: DrumMap) -> Self {
        Self {
            playing: false,
            bpm: bpm.clamp(40.0, 240.0),
            step_index: 0,
            bar_count: 0,
            current: Pattern::default(),
            previous: None,
            queued: None,
            muted: HashSet::new(),
            drum_map,
            pending_nudge_ms: 0,
            active_notes: Vec::new(),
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

    /// Advance one 16th-note step, firing MIDI NoteOn events and handling bar transitions.
    pub fn tick_step(&mut self, sink: &dyn MidiSink) {
        self.flush_note_offs(sink);

        let step_in_bar = self.step_index % 16;
        if step_in_bar == 0 {
            if self.step_index > 0 {
                self.bar_count += 1;
            }
            self.advance_bar_transition();
        }

        let hits = self.current.hits_at(self.step_index, &self.muted);
        let ch = self.drum_map.channel;
        for (voice, vel) in hits {
            if let Some(note) = self.drum_map.note_for(voice) {
                sink.send_note_on(ch, note, vel);
                self.active_notes.push((ch, note));
            }
        }

        self.step_index = (self.step_index + 1) % self.current.steps.max(16);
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
        let mut st = self.state.lock().unwrap();
        if !st.playing {
            st.playing = true;
            st.step_index = 0;
            st.bar_count = 0;
            if self.send_clock && self.clock_source == ClockSource::Internal {
                self.sink.send_start();
            }
        }
    }

    pub fn stop(&self) {
        let mut st = self.state.lock().unwrap();
        if st.playing {
            st.playing = false;
            st.flush_note_offs(self.sink.as_ref());
            if self.send_clock {
                self.sink.send_stop();
            }
        }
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

    /// Spawn the real-time sequencer background thread for the configured clock source.
    pub fn spawn_loop(
        &self,
        clock_rx: Option<mpsc::Receiver<MidiClockMsg>>,
    ) -> std::thread::JoinHandle<()> {
        let handle = self.clone();
        std::thread::spawn(move || match handle.clock_source {
            ClockSource::Internal => run_internal_loop(&handle),
            ClockSource::Link => {
                if let Some(link) = handle.link.clone() {
                    run_link_loop(&handle, &link);
                } else {
                    run_internal_loop(&handle);
                }
            }
            ClockSource::Drumbrute => {
                if let Some(rx) = clock_rx {
                    run_drumbrute_loop(&handle, handle.link.as_deref(), rx);
                } else {
                    run_internal_loop(&handle);
                }
            }
        })
    }
}

fn run_internal_loop(handle: &SequencerHandle) {
    let mut next_tick = Instant::now();
    let mut sub_tick: u8 = 0; // 6 MIDI clock pulses per 16th note (24 PPQN)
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
            if sub_tick == 0 {
                let mut st = handle.state.lock().unwrap();
                st.tick_step(handle.sink.as_ref());
            } else if sub_tick == 3 {
                let mut st = handle.state.lock().unwrap();
                st.flush_note_offs(handle.sink.as_ref());
            }
            sub_tick = (sub_tick + 1) % 6;
        } else {
            sub_tick = 0;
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
    let mut next_pulse_index: i64 = 0;
    let mut nudge_offset_us: i64 = 0;

    loop {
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
                st.step_index = next_step.rem_euclid(steps) as usize;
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

        let sub = next_pulse_index.rem_euclid(6);
        if sub == 0 {
            let (_, tempo) = link.beat_and_tempo(now_micros);
            let mut st = handle.state.lock().unwrap();
            st.bpm = tempo.clamp(40.0, 240.0);
            st.tick_step(handle.sink.as_ref());
        } else if sub == 3 {
            let mut st = handle.state.lock().unwrap();
            st.flush_note_offs(handle.sink.as_ref());
        }

        next_pulse_index += 1;
    }
}

/// Process a single incoming hardware MIDI clock/transport message in DrumBrute-master mode.
/// Returns `Some(bpm)` when a fresh smoothed BPM estimate is computed.
pub fn apply_drumbrute_clock_msg(
    st: &mut SequencerState,
    sink: &dyn MidiSink,
    tracker: &mut MidiClockTracker,
    sub_tick: &mut u8,
    msg: MidiClockMsg,
) -> Option<f64> {
    match msg {
        MidiClockMsg::Start => {
            *sub_tick = 0;
            st.playing = true;
            st.step_index = 0;
            st.bar_count = 0;
            None
        }
        MidiClockMsg::Continue => {
            st.playing = true;
            None
        }
        MidiClockMsg::Stop => {
            *sub_tick = 0;
            st.playing = false;
            st.flush_note_offs(sink);
            None
        }
        MidiClockMsg::Pulse(ts) => {
            let new_bpm = tracker.on_pulse(ts);
            if let Some(bpm) = new_bpm {
                st.bpm = bpm;
            }
            if st.playing {
                if *sub_tick == 0 {
                    st.tick_step(sink);
                } else if *sub_tick == 3 {
                    st.flush_note_offs(sink);
                }
                *sub_tick = (*sub_tick + 1) % 6;
            }
            new_bpm
        }
    }
}

fn run_drumbrute_loop(
    handle: &SequencerHandle,
    link: Option<&LinkBridge>,
    rx: mpsc::Receiver<MidiClockMsg>,
) {
    let mut tracker = MidiClockTracker::default();
    let mut sub_tick: u8 = 0;
    let mut last_link_push = Instant::now() - Duration::from_secs(1);
    let mut last_pushed_bpm = 0.0_f64;

    loop {
        let msg = match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(m) => m,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };

        let new_bpm = {
            let mut st = handle.state.lock().unwrap();
            apply_drumbrute_clock_msg(&mut st, handle.sink.as_ref(), &mut tracker, &mut sub_tick, msg)
        };

        if let (Some(bpm), Some(link)) = (new_bpm, link) {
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
        let mut sub_tick = 0_u8;

        apply_drumbrute_clock_msg(&mut st, &sink, &mut tracker, &mut sub_tick, MidiClockMsg::Start);
        assert!(st.playing);

        let mut t = Instant::now();
        // 135 BPM at 24 PPQN.
        let pulse_us = 60_000_000.0 / (135.0 * 24.0);
        for _ in 0..12 {
            apply_drumbrute_clock_msg(
                &mut st,
                &sink,
                &mut tracker,
                &mut sub_tick,
                MidiClockMsg::Pulse(t),
            );
            t += Duration::from_secs_f64(pulse_us / 1_000_000.0);
        }

        // 12 pulses = 2 16th-note steps (step 0 and step 1 fired, step_index now 2).
        assert_eq!(st.step_index, 2);
        assert!((st.bpm - 135.0).abs() < 0.2, "bpm={}", st.bpm);

        apply_drumbrute_clock_msg(&mut st, &sink, &mut tracker, &mut sub_tick, MidiClockMsg::Stop);
        assert!(!st.playing);
    }
}
