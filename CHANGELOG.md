# Changelog

## v1.0.0 — Complete Standalone DrumBrute Sequencer, MCP Server & Visual Bridge

### Sequencer, Clock & Hardware Control
- **24 PPQN Real-Time MIDI Sequencer** with 3 clock modes (`internal`, `link`, `drumbrute`), runtime switching that preserves active Ableton Link transport, jitter-smoothed hardware clock tracking, and `±250 ms` phase nudge.
- **Full Sequencer Performance Parity:** `16/32/48/64` step pages with Auto-Follow, global & per-voice Swing (`50–75%`) and Randomness (`0–100%`), Polyrhythm / Last Step (`1–64` per voice), Time Divisions (`1/8`–`1/32` & triplets), Step Repeat (`1–4` hold strip), Pause/Continue (`0xFB`), Tap Tempo, Solo/Mute (`Shift: Clear`), Accent Paint, Erase Voice, Copy Bar, live **● Record** pad overdubbing, and **Roller** stutters (`1/4`–`1/32`) with optional `TX→HW`.
- **43-Register Bidirectional Arturia `0x41` SysEx MCC Panel:** Live firmware inquiry, `Sync All` with auto-syncing `DrumMap` / MIDI channel / Roller CC, and hardware Bank/Pattern (`CC 0 + PC`) + Song (`0xF3`) recall — standalone on Linux and Windows 11 without Arturia MCC.

### Web UI & Offline Audio Preview
- **Dual-Mode Zero-Build Web UI (`GET /`, SSE `GET /api/events`):** 1-click toggle between the **Full Overhead DrumBrute Hardware Chassis** (SVG 7-segment BPM, pointer-captured knobs, Y-axis velocity pads, `ANALOG · PATCH SHEET` recall with cyan ghost markers) and the **Compact Live Gig Deck** (`>= 44px` touch targets).
- **Opt-In Web Audio 17-Voice Analog Drum Preview (`🔊 Local Preview`):** Synthesizes all 17 voices, Metronome, and real-time Steiner-Parker filter sweeps offline (OFF by default to prevent doubling hardware audio).
- **Pattern Library, Song Chains & Portable Backup:** Bank `A–D × 16` presets with atomic Bank/Slot validation & deduplication, Song Chain Builder, and 1-click **⬇ Export / ⬆ Import** JSON backup (`GET /api/library/export`, `POST /api/library/import`).

### AI / MCP & Visual Stage Integration
- **7 MCP Tools (`--mcp-stdio` & HTTP `POST /mcp`):** `get_state`, `queue_pattern`, `transport` (including `tap_tempo`), `mute_voices`, `list_library`, `load_preset`, and `song_mode`.
- **Local LLM Beat Prompting (`--llm-url`, `--llm-model`):** Proxy-bypassed Ollama / LM Studio client with voice-alias normalization and automatic step snapping.
- **UDP OSC Trigger Bridge (`--osc-target`, IPv4 & IPv6):** Zero-dependency OSC 1.0 out emitting `/drumbrute/hit/<voice>`, `/drumbrute/hit`, `/drumbrute/bar`, `/drumbrute/step`, and `/drumbrute/transport` for Resolume / `VJ-Link`.

### Verification & CI
- **47/47** offline unit tests passing (`cargo test`).
- Automated **Build & Release** GitHub Actions workflow attaching Windows (`drumbrute-mcp-windows-x86_64.exe`) and Linux (`drumbrute-mcp-linux-x86_64`) release binaries on `v*` tags.
