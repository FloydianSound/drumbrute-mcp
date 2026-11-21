# DrumBrute MIDI Map, Pattern Notation & MCP API

## 1. Factory MIDI Map (Original Arturia DrumBrute)

Default channel is **MIDI Channel 10** (`channel: 9`, 0-indexed).

| Voice | MIDI Note | Voice | MIDI Note |
| :--- | :---: | :--- | :---: |
| `kick1` | `36` | `tom_high` | `45` |
| `kick2` | `37` | `conga_low` | `46` |
| `snare` | `38` | `tom_low` | `47` |
| `clap` | `39` | `cymbal` | `48` |
| `rim` | `40` | `rev_cymbal` | `49` |
| `claves` | `41` | `maracas` | `50` |
| `hat_closed` | `42` | `tambourine` | `51` |
| `hat_open` | `43` | `zap` | `52` |
| `conga_high` | `44` | | |

Override with `--drum-map <path.json>`:
```json
{
  "channel": 9,
  "notes": { "kick1": 36, "snare": 38, "hat_closed": 42 }
}
```

## 2. Step Notation & Transitions

Each voice string accepts `16`, `32`, `48`, or `64` non-whitespace characters (shorter strings tile across the pattern):
- `X` = accent (`120`)
- `x` = normal (`90`)
- `o` = ghost (`45`)
- `.`, `-`, `_` = rest (`0`)

Clicking steps in the Web UI cycles velocities `.` (`0`) → `x` (`90`) → `X` (`120`) → `o` (`45`) → `.` (`0`).

**Transition modes** (`queue_pattern` / pattern preset Load / Web UI dropdown):
- `immediate` — swap right away.
- `next_bar` — swap cleanly on beat 1 of the next bar.
- `fill_1bar` — play a generated 1-bar turnaround fill, then drop the target pattern on the following bar.
- `morph_4bars` — progressively blend incoming voices over 3 bars (with bar-3 fill), landing the full target on bar 4.

## 3. HTTP & MCP Endpoints

When running without `--mcp-stdio`, the HTTP server (`--listen`, default `0.0.0.0:8765`) serves:
- `GET /`, `GET /ui/style.css`, `GET /ui/synth.js`, `GET /ui/app.js` — Interactive DrumBrute Hardware Controller & DJ Web UI (embedded via `include_str!` from `src/ui/{index.html,style.css,synth.js,app.js}`): 1-click toggle between **Full Overhead Hardware Chassis** (SVG 7-segment display, pointer-captured rotary knobs, Y-axis velocity pads, `Bank`/`Ptrn`/`Song`/`Step`/`Last Step`/`Shift` modes, and **`ANALOG · PATCH SHEET`** voice/filter knob recall with cyan ghost markers) and **Compact Live Gig Deck** (`>= 44px` touch tabs), opt-in **`🔊 Local Preview`** (zero-dependency Web Audio API 17-voice synth + Steiner-Parker `lowpass`/`highpass`/`bypass` filter + Metronome driven by `hit_seq`/`recent_hits`, OFF by default), plus real-time SSE updates, clock switcher `INT` / `LINK` / `DB→LINK`, Arturia `0x41` SysEx MCC panel, `1/4–1/32` Roller touch strip, Song Chain Builder, and live MIDI monitor.
- `GET /api/state` — JSON `SequencerSnapshot` (`playing`, `paused`, `recording`, `roller_division`, `bpm`, `bar`, `step_in_bar`, `step_index`, `pattern_name`, `pattern_steps`, `pattern_notation`, `time_division`, `swing`, `randomness`, `polyrhythm`, `voice_lengths`, `voice_swing`, `voice_randomness`, `voice_steps`, `step_repeat_len`, `accent_paint`, `active_song`, `patch_sheet`, `hit_seq`, `recent_hits`, `clock_source`, `send_clock`, `link_peers`, `midi_port`, `midi_in_port`, `muted_voices`, `soloed_voices`, `active_voices`, `recent_midi`).
- `GET /api/events` — Server-Sent Events (`text/event-stream`) pushing `SequencerSnapshot` JSON immediately on step ticks, swung hits, Roller hits/releases, hardware `NoteOn` flashes (~120 ms), transport/clock switches, and Web UI / MCP actions.
- `GET /api/patterns` — List saved pattern presets from `--patterns-file` (`drumbrute-patterns.json`).
- `POST /api/patterns` — `{ "name": "...", "include_bpm": true, "bank": 0..3, "slot": 0..15, "patch_sheet": {...} }` saves the current pattern + optional BPM, Bank/Slot address, and analog Patch Sheet.
- `POST /api/patterns/{name}/load` — `{ "transition": "next_bar", "apply_bpm": false, "sync_hardware": false }` queues a saved preset through `TransitionMode` and optionally recalls its `(bank, slot)` on hardware via `CC 0 + PC`.
- `DELETE /api/patterns/{name}` — Deletes a saved pattern preset from disk.
- `GET /api/songs` — List saved Song Chains (`[{ pattern, bars }]`, `loop_song`).
- `POST /api/songs` — `{ "name": "...", "steps": [{ "pattern": "...", "bars": 4 }], "loop_song": true }` saves a Song Chain to `--patterns-file`.
- `DELETE /api/songs/{name}` — Deletes a saved Song Chain from disk.
- `POST /api/songs/{name}/play` — Resolves and immediately starts playing a Song Chain from bar 1, advancing entries at bar boundaries.
- `GET /api/library/export` — Downloads the full `--patterns-file` library (patterns, patch sheets, and songs) as `drumbrute-patterns.json`.
- `POST /api/library/import` — `{ "patterns": {...}, "songs": {...}, "replace": false }` validates patterns, songs, and `(bank, slot)` bounds (`0..=3`, `0..=15`) atomically, clears colliding Bank/Slot assignments, and merges (or replaces) into `--patterns-file`.
- `GET /api/hardware` — Returns firmware version, synced `0x41` SysEx register values, and the complete 43-parameter DrumBrute MCC schema (`Controller`, `Global`, `Roller`, `Transport`, `Drum Map`).
- `POST /api/hardware/sync` — Queries Universal Device Inquiry (`F0 7E 7F 06 01 F7`) and reads all 43 `0x41` registers from the connected DrumBrute (auto-syncing `DrumMap`, MIDI channel, and Roller CC).
- `POST /api/hardware/param` — `{ "param": 43, "value": 1 }` validates and writes any of the 43 Arturia `0x41` registers via SysEx.
- `POST /api/hardware/program` — `{ "bank": 0..3, "pattern": 0..15 }` (`CC 0` + `PC`) or `{ "song": 0..15 }` (`0xF3`) to recall hardware DrumBrute banks, patterns, or songs.
- `POST /api/control` — `{ "action": "play" | "pause" | "stop" | "tap_tempo" | "toggle_rec" | "set_clock_source" | "set_swing" | "set_randomness" | "set_time_division" | "toggle_polyrhythm" | "set_voice_last_step" | "set_step_repeat" | "set_roller" | "toggle_roller_tx_hw" | "trigger_voice" | "toggle_step" | "cycle_step" | "set_step_velocity" | "clear_pattern" | "clear_voice" | "copy_bar" | "toggle_accent_paint" | "stop_song" | "set_patch_sheet" | "set_steps" | "sysex_param" | "revert" | "nudge_ms" | "set_bpm" | "bpm_delta" | "toggle_mute" | "toggle_solo" | "clear_solo" | "clear_mute_solo" | "unmute_all", ... }` (`set_swing`/`set_randomness` accept `"clear": true` with `"voice"` to reset per-voice overrides back to global).
- `POST /api/prompt` — `{ "prompt": "...", "transition": "fill_1bar" }` → forwards to `--llm-url` (`--llm-model`) and queues the returned pattern.
- `POST /mcp` — Streamable HTTP JSON-RPC 2.0 MCP endpoint (same tools as `--mcp-stdio`).

### MCP Tools (`tools/list`)
- `get_state` — Current snapshot, all 17 voices, and notation legend.
- `queue_pattern` — Queue `voices`, `name`, `steps` (`16|32|48|64`), `transition`, `mode` (`replace|layer`), and optional `bpm`, `swing`, `randomness`, `time_division`, `polyrhythm`, `voice_lengths`.
- `transport` — `play`, `pause`, `stop`, `set_bpm`, `tap_tempo`, `nudge_ms`, `revert`.
- `mute_voices` — `mute`, `unmute`, `clear_all`, `solo`, `unsolo`, `clear_solo`.
- `list_library` — List all saved pattern presets and Song Chains.
- `load_preset` — Load a saved preset by `name` with optional `transition`, `apply_bpm`, and `sync_hardware`.
- `song_mode` — `play` (with `name`) or `stop` a saved Song Chain.

### UDP OSC Out (`--osc-target <HOST:PORT>`)
Supports both IPv4 (`127.0.0.1:7000`) and IPv6 (`[::1]:7000`) targets, binding the matching local socket family automatically:
- `/drumbrute/hit/<voice>` (`float 0.0..1.0`) — Normalized velocity per fired voice (`seq`, `roller`, `pad`, `midi_in`, `metro`).
- `/drumbrute/hit` (`string voice`, `int32 velocity`, `float norm`, `string source`) — Combined hit event.
- `/drumbrute/bar` (`int32 bar`, `float bpm`) — Emitted on bar boundaries and playback start at step 0.
- `/drumbrute/step` (`int32 bar`, `int32 step_in_bar`, `int32 step_index`, `float bpm`) — Emitted on playback start and step advance while playing.
- `/drumbrute/transport` (`int32 playing`) — `1` on play, `0` on stop/pause.
