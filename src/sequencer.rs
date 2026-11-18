use crate::drumbrute::{DrumMap, Pattern, PatternMode, TransitionMode};
use crate::midi::MidiSink;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

    pub fn snapshot(&self, midi_port: &str) -> SequencerSnapshot {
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
}

impl SequencerHandle {
    pub fn new(bpm: f64, drum_map: DrumMap, sink: Arc<dyn MidiSink>, send_clock: bool) -> Self {
        Self {
            state: Arc::new(Mutex::new(SequencerState::new(bpm, drum_map))),
            sink,
            send_clock,
        }
    }

    pub fn snapshot(&self) -> SequencerSnapshot {
        self.state.lock().unwrap().snapshot(self.sink.port_name())
    }

    pub fn play(&self) {
        let mut st = self.state.lock().unwrap();
        if !st.playing {
            st.playing = true;
            st.step_index = 0;
            st.bar_count = 0;
            if self.send_clock {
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
        let mut st = self.state.lock().unwrap();
        st.bpm = bpm.clamp(40.0, 240.0);
        st.bpm
    }

    pub fn nudge_ms(&self, delta_ms: i64) {
        let mut st = self.state.lock().unwrap();
        st.pending_nudge_ms = (st.pending_nudge_ms + delta_ms).clamp(-250, 250);
    }

    /// Spawn the real-time sequencer background thread.
    pub fn spawn_loop(&self) -> std::thread::JoinHandle<()> {
        let handle = self.clone();
        std::thread::spawn(move || {
            let mut next_tick = Instant::now();
            let mut sub_tick: u8 = 0; // 6 MIDI clock pulses per 16th note (24 PPQN)
            loop {
                let (playing, bpm, nudge_ms) = {
                    let mut st = handle.state.lock().unwrap();
                    let nudge = std::mem::take(&mut st.pending_nudge_ms);
                    (st.playing, st.bpm, nudge)
                };

                // 24 PPQN pulse duration = 60 / (bpm * 24) seconds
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
                    // Recover cleanly from sleep/pause spikes without burst-catching up.
                    next_tick = now;
                }
            }
        })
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
}
