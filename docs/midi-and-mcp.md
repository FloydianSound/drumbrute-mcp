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
- `GET /` — Interactive DrumBrute Hardware Controller & DJ Web UI (`src/ui.html`: real-time SSE updates, clock switcher `INT` / `LINK` / `DB→LINK`, Arturia `0x41` SysEx quick-toggles, `1/4–1/32` Roller touch strip, `16/32/48/64` step pages with `.→x→X→o` velocity cycling, auto-flashing `1×12` `Type` pads, pattern presets, Clear button, and live MIDI monitor).
- `GET /api/state` — JSON `SequencerSnapshot` (`playing`, `recording`, `roller_division`, `bpm`, `bar`, `step_in_bar`, `step_index`, `pattern_name`, `pattern_steps`, `pattern_notation`, `clock_source`, `send_clock`, `link_peers`, `midi_port`, `midi_in_port`, `muted_voices`, `active_voices`, `recent_midi`).
- `GET /api/events` — Server-Sent Events (`text/event-stream`) pushing `SequencerSnapshot` JSON immediately on step ticks, Roller hits/releases, hardware `NoteOn` flashes (~120 ms), transport/clock switches, and Web UI / MCP actions.
- `GET /api/patterns` — List saved pattern presets from `--patterns-file` (`drumbrute-patterns.json`).
- `POST /api/patterns` — `{ "name": "...", "include_bpm": true }` saves the current pattern + optional BPM.
- `POST /api/patterns/{name}/load` — `{ "transition": "next_bar", "apply_bpm": false }` queues a saved preset through `TransitionMode`.
- `DELETE /api/patterns/{name}` — Deletes a saved pattern preset from disk.
- `GET /api/hardware` — Returns firmware version, synced `0x41` SysEx register values, and the complete 43-parameter DrumBrute MCC schema (`Controller`, `Global`, `Roller`, `Transport`, `Drum Map`).
- `POST /api/hardware/sync` — Queries Universal Device Inquiry (`F0 7E 7F 06 01 F7`) and reads all 43 `0x41` registers from the connected DrumBrute (auto-syncing `DrumMap`, MIDI channel, and Roller CC).
- `POST /api/hardware/param` — `{ "param": 43, "value": 1 }` validates and writes any of the 43 Arturia `0x41` registers via SysEx.
- `POST /api/hardware/program` — `{ "bank": 0..3, "pattern": 0..15 }` (`CC 0` + `PC`) or `{ "song": 0..15 }` (`0xF3`) to recall hardware DrumBrute banks, patterns, or songs.
- `POST /api/control` — `{ "action": "play" | "stop" | "toggle_rec" | "set_clock_source" | "set_roller" | "toggle_roller_tx_hw" | "trigger_voice" | "toggle_step" | "cycle_step" | "clear_pattern" | "set_steps" | "sysex_param" | "revert" | "nudge_ms" | "bpm_delta" | "toggle_mute" | "unmute_all", ... }`.
- `POST /api/prompt` — `{ "prompt": "...", "transition": "fill_1bar" }` → forwards to `--llm-url` (`--llm-model`) and queues the returned pattern.
- `POST /mcp` — Streamable HTTP JSON-RPC 2.0 MCP endpoint (same tools as `--mcp-stdio`).

### MCP Tools (`tools/list`)
- `get_state` — Current snapshot, all 17 voices, and notation legend.
- `queue_pattern` — Queue `voices`, `name`, `steps` (`16|32|48|64`), `transition`, `mode` (`replace|layer`), and optional `bpm`.
- `transport` — `play`, `stop`, `set_bpm`, `nudge_ms`, `revert`.
- `mute_voices` — `mute`, `unmute`, `clear_all`.
