use crate::sequencer::{SequencerHandle, SequencerSnapshot};
use std::net::SocketAddr;
use tokio::net::{UdpSocket, lookup_host};

#[derive(Debug, Clone, PartialEq)]
pub enum OscArg {
    Int(i32),
    Float(f32),
    Str(String),
}

fn push_osc_str(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
    while !buf.len().is_multiple_of(4) {
        buf.push(0);
    }
}

/// Encode a single OSC 1.0 message (address + type-tag + big-endian arguments).
pub fn encode_message(address: &str, args: &[OscArg]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(64);
    push_osc_str(&mut buf, address);

    let mut tags = String::with_capacity(1 + args.len());
    tags.push(',');
    for arg in args {
        tags.push(match arg {
            OscArg::Int(_) => 'i',
            OscArg::Float(_) => 'f',
            OscArg::Str(_) => 's',
        });
    }
    push_osc_str(&mut buf, &tags);

    for arg in args {
        match arg {
            OscArg::Int(v) => buf.extend_from_slice(&v.to_be_bytes()),
            OscArg::Float(v) => buf.extend_from_slice(&v.to_be_bytes()),
            OscArg::Str(s) => push_osc_str(&mut buf, s),
        }
    }
    buf
}

#[derive(Debug, Default)]
pub struct OscBridgeState {
    initialized: bool,
    last_hit_seq: u64,
    last_playing: bool,
    last_bar: u64,
    last_step_in_bar: usize,
}

impl OscBridgeState {
    pub fn collect_messages(&mut self, snap: &SequencerSnapshot) -> Vec<Vec<u8>> {
        if !self.initialized {
            self.initialized = true;
            self.last_hit_seq = snap.hit_seq;
            self.last_playing = snap.playing;
            self.last_bar = snap.bar;
            self.last_step_in_bar = snap.step_in_bar;
            return Vec::new();
        }

        let mut packets = Vec::new();
        let started_playing = snap.playing && !self.last_playing;

        if snap.playing != self.last_playing {
            self.last_playing = snap.playing;
            packets.push(encode_message(
                "/drumbrute/transport",
                &[OscArg::Int(i32::from(snap.playing))],
            ));
        }

        for hit in &snap.recent_hits {
            if hit.seq > self.last_hit_seq {
                let norm = (hit.velocity as f32 / 127.0).clamp(0.0, 1.0);
                packets.push(encode_message(
                    &format!("/drumbrute/hit/{}", hit.voice),
                    &[OscArg::Float(norm)],
                ));
                packets.push(encode_message(
                    "/drumbrute/hit",
                    &[
                        OscArg::Str(hit.voice.clone()),
                        OscArg::Int(i32::from(hit.velocity)),
                        OscArg::Float(norm),
                        OscArg::Str(hit.source.clone()),
                    ],
                ));
                self.last_hit_seq = hit.seq;
            }
        }

        if snap.playing
            && (started_playing
                || snap.bar != self.last_bar
                || snap.step_in_bar != self.last_step_in_bar)
        {
            if snap.bar != self.last_bar || snap.step_in_bar == 0 {
                packets.push(encode_message(
                    "/drumbrute/bar",
                    &[OscArg::Int(snap.bar as i32), OscArg::Float(snap.bpm as f32)],
                ));
            }
            packets.push(encode_message(
                "/drumbrute/step",
                &[
                    OscArg::Int(snap.bar as i32),
                    OscArg::Int(snap.step_in_bar as i32),
                    OscArg::Int(snap.step_index as i32),
                    OscArg::Float(snap.bpm as f32),
                ],
            ));
            self.last_bar = snap.bar;
            self.last_step_in_bar = snap.step_in_bar;
        }

        packets
    }
}

fn osc_bind_addr(remote: SocketAddr) -> &'static str {
    if remote.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    }
}

pub async fn spawn_osc_bridge(
    seq: SequencerHandle,
    target: String,
) -> std::io::Result<tokio::task::JoinHandle<()>> {
    let remote = lookup_host(&target).await?.next().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("could not resolve OSC target '{target}'"),
        )
    })?;
    let sock = UdpSocket::bind(osc_bind_addr(remote)).await?;
    sock.connect(remote).await?;
    let mut rx = seq.subscribe_state();

    Ok(tokio::spawn(async move {
        let mut tracker = OscBridgeState::default();
        let initial = seq.snapshot();
        let _ = tracker.collect_messages(&initial);

        while rx.changed().await.is_ok() {
            let snap = seq.snapshot();
            for pkt in tracker.collect_messages(&snap) {
                let _ = sock.send(&pkt).await;
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drumbrute::DrumMap;
    use crate::midi::DryRunMidiSink;
    use crate::sequencer::AudioHit;
    use std::sync::Arc;

    #[test]
    fn encodes_osc_message_with_4byte_padding() {
        let pkt = encode_message("/drumbrute/hit/kick1", &[OscArg::Float(1.0)]);
        assert_eq!(pkt.len() % 4, 0);
        // "/drumbrute/hit/kick1\0\0\0\0" (24 bytes) + ",f\0\0" (4 bytes) + 1.0f32 BE (4 bytes)
        assert_eq!(pkt.len(), 32);
        assert_eq!(&pkt[0..20], b"/drumbrute/hit/kick1");
        assert_eq!(&pkt[20..24], &[0, 0, 0, 0]);
        assert_eq!(&pkt[24..28], b",f\0\0");
        assert_eq!(&pkt[28..32], &1.0f32.to_be_bytes());
    }

    #[test]
    fn bridge_state_emits_transport_hits_and_bar_diffs() {
        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(128.0, DrumMap::default(), sink, false);
        let mut snap = seq.snapshot();
        let mut tracker = OscBridgeState::default();

        // First snapshot initializes baseline without emitting stale data.
        assert!(tracker.collect_messages(&snap).is_empty());

        snap.playing = true;
        snap.bar = 1;
        snap.step_in_bar = 0;
        snap.hit_seq = 1;
        snap.recent_hits.push(AudioHit {
            seq: 1,
            voice: "kick1".to_string(),
            velocity: 127,
            source: "seq".to_string(),
        });

        let packets = tracker.collect_messages(&snap);
        // transport + hit/kick1 + hit + bar + step = 5 OSC packets
        assert_eq!(packets.len(), 5);
        assert!(packets[0].starts_with(b"/drumbrute/transport\0"));
        assert!(packets[1].starts_with(b"/drumbrute/hit/kick1\0"));
        assert!(packets[2].starts_with(b"/drumbrute/hit\0"));
        assert!(packets[3].starts_with(b"/drumbrute/bar\0"));
        assert!(packets[4].starts_with(b"/drumbrute/step\0"));

        // Re-sending identical snapshot emits nothing.
        assert!(tracker.collect_messages(&snap).is_empty());
    }

    #[test]
    fn bridge_state_emits_bar_and_step_on_play_start_at_bar0_step0() {
        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(128.0, DrumMap::default(), sink, false);
        let mut snap = seq.snapshot();
        snap.bar = 0;
        snap.step_in_bar = 0;
        let mut tracker = OscBridgeState::default();

        assert_eq!(snap.bar, 0);
        assert_eq!(snap.step_in_bar, 0);
        assert!(!snap.playing);
        assert!(tracker.collect_messages(&snap).is_empty());

        // Starting playback on Bar 0, Step 0 must still emit /transport, /bar, and /step.
        snap.playing = true;
        let packets = tracker.collect_messages(&snap);
        assert_eq!(packets.len(), 3);
        assert!(packets[0].starts_with(b"/drumbrute/transport\0"));
        assert!(packets[1].starts_with(b"/drumbrute/bar\0"));
        assert!(packets[2].starts_with(b"/drumbrute/step\0"));

        // Identical snapshot does not duplicate.
        assert!(tracker.collect_messages(&snap).is_empty());
    }

    #[test]
    fn osc_bind_addr_matches_target_address_family() {
        let v4: SocketAddr = "127.0.0.1:7000".parse().unwrap();
        let v6: SocketAddr = "[::1]:7000".parse().unwrap();
        assert_eq!(osc_bind_addr(v4), "0.0.0.0:0");
        assert_eq!(osc_bind_addr(v6), "[::]:0");
    }
}
