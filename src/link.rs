use rusty_link::{AblLink, SessionState};
use std::sync::Mutex;

const QUANTUM: f64 = 4.0;

/// Thin thread-safe bridge to Ableton Link (`abl_link`).
pub struct LinkBridge {
    link: AblLink,
    session: Mutex<SessionState>,
}

impl LinkBridge {
    #[cfg(test)]
    pub fn test_lock() -> std::sync::MutexGuard<'static, ()> {
        static LINK_TEST_LOCK: Mutex<()> = Mutex::new(());
        LINK_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(test)]
    pub fn new(initial_bpm: f64) -> Self {
        Self::new_with_enabled(initial_bpm, true)
    }

    pub fn new_with_enabled(initial_bpm: f64, enabled: bool) -> Self {
        let clamped = initial_bpm.clamp(40.0, 240.0);
        let link = AblLink::new(clamped);
        link.enable_start_stop_sync(true);
        link.enable(enabled);
        Self {
            link,
            session: Mutex::new(SessionState::new()),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.link.enable(enabled);
    }

    #[cfg(test)]
    pub fn is_enabled(&self) -> bool {
        self.link.is_enabled()
    }

    pub fn peers(&self) -> u64 {
        self.link.num_peers()
    }

    pub fn clock_micros(&self) -> i64 {
        self.link.clock_micros()
    }

    pub fn tempo(&self) -> f64 {
        let mut ss = self.session.lock().unwrap();
        self.link.capture_app_session_state(&mut ss);
        ss.tempo()
    }

    pub fn beat_and_tempo(&self, time_micros: i64) -> (f64, f64) {
        let mut ss = self.session.lock().unwrap();
        self.link.capture_app_session_state(&mut ss);
        (ss.beat_at_time(time_micros, QUANTUM), ss.tempo())
    }

    pub fn time_at_beat(&self, beat: f64) -> i64 {
        let mut ss = self.session.lock().unwrap();
        self.link.capture_app_session_state(&mut ss);
        ss.time_at_beat(beat, QUANTUM)
    }

    pub fn set_tempo(&self, bpm: f64) {
        let clamped = bpm.clamp(40.0, 240.0);
        let now = self.link.clock_micros();
        let mut ss = self.session.lock().unwrap();
        self.link.capture_app_session_state(&mut ss);
        ss.set_tempo(clamped, now);
        self.link.commit_app_session_state(&ss);
    }

    pub fn is_playing(&self) -> bool {
        let mut ss = self.session.lock().unwrap();
        self.link.capture_app_session_state(&mut ss);
        ss.is_playing()
    }

    pub fn set_is_playing(&self, playing: bool) {
        let now = self.link.clock_micros();
        let mut ss = self.session.lock().unwrap();
        self.link.capture_app_session_state(&mut ss);
        ss.set_is_playing(playing, now);
        self.link.commit_app_session_state(&ss);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_bridge_updates_tempo_and_maps_beats() {
        let _guard = LinkBridge::test_lock();
        let link = LinkBridge::new(124.0);
        assert!((link.tempo() - 124.0).abs() < 0.01);

        link.set_tempo(132.0);
        assert!((link.tempo() - 132.0).abs() < 0.01);

        let now = link.clock_micros();
        let (beat, _) = link.beat_and_tempo(now);
        let t_next = link.time_at_beat(beat + 1.0);
        // At 132 BPM, 1 beat is ~454,545 us.
        let delta_us = t_next - now;
        assert!((440_000..=470_000).contains(&delta_us), "delta_us={delta_us}");

        assert!(!link.is_playing());
        link.set_is_playing(true);
        assert!(link.is_playing());
        link.set_is_playing(false);
        assert!(!link.is_playing());
    }
}
