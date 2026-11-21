# Clock Modes & Ableton Link Sync

`drumbrute-mcp` runs a dedicated **24 PPQN** sequencer thread (6 pulses per 16th-note step: `NoteOn` on pulse `0`, `NoteOff` on pulse `3`). Select the clock master with `--clock-source <internal|link|drumbrute>` (or `DRUMBRUTE_CLOCK_SOURCE`).

## 1. Mode Matrix

| Mode | Clock Master | DrumBrute `Sync` Setting | Outgoing `0xF8` (`--send-clock`) | Ableton Link |
| :--- | :--- | :--- | :--- | :--- |
| `internal` | `drumbrute-mcp` (`--bpm`) | `USB` (if using `--send-clock`) or `INT` (notes only) | Optional | Disabled |
| `link` | Ableton Link (e.g. Traktor Pro 4) | `USB` (recommended with `--send-clock`) | Optional | **Follows** Link BPM + 4-beat phase; UI/MCP `set_bpm` pushes to Link |
| `drumbrute` | DrumBrute hardware Tempo knob | **`INT` (Internal)** | **Auto-disabled** (prevents clock loops) | **Pushes** smoothed BPM to Link |

> Runtime Web UI switching (`INT` / `LINK` / `DB→LINK`) enables or disables Ableton Link cleanly while preserving live Link transport (switching to `LINK` syncs BPM and joins active Link playback without stopping peers).

## 2. DrumBrute Tempo Master (`--clock-source drumbrute`)

Use this when you want the DrumBrute's physical **Rate/Tempo** knob and **Play/Stop** buttons to drive both the AI sequencer and Traktor Pro 4 / Resolume over Ableton Link:

1. Set the DrumBrute's hardware **Sync** switch/setting to **Internal**.
2. Keep the active DrumBrute hardware pattern **empty/cleared** (unless you intend to layer hardware steps on top of AI patterns).
3. Launch:
   ```bash
   drumbrute-mcp --clock-source drumbrute
   ```
4. Press **Play** on the DrumBrute (`0xFA` Start starts the AI sequencer at step 1; `0xFC` Stop stops it and flushes active notes).

### How Jitter Smoothing Works
- `MidirInput` (`Ignore::None`) forwards raw `0xF8` timestamps to `MidiClockTracker`.
- Intervals outside `4,000–150,000 µs` (`<16.7 BPM` gap or `>625 BPM` glitch) reset the tracker cleanly.
- Normal `0xF8` intervals pass through an adaptive EMA (`α = 0.12` steady-state to damp ±1 ms USB frame jitter; `α = 0.35` when delta `> 5%` to follow fast knob sweeps).
- Link tempo updates are throttled (`>= 45 ms` interval and `>= 0.05 BPM` delta or `250 ms` heartbeat) and use `set_tempo` (never `force_beat_at_time`) so Traktor's audio phase does not jump mid-set.

## 3. Traktor / Link Master (`--clock-source link`)

Use this when **Traktor Pro 4** (with Ableton Link enabled) is your deck master:

1. Set the DrumBrute's hardware **Sync** to **USB**.
2. Launch:
   ```bash
   drumbrute-mcp --clock-source link --send-clock --autostart
   ```
3. `drumbrute-mcp` joins Link (`QUANTUM = 4.0`, Start/Stop Sync enabled), snaps playback start to the next 16th-note boundary on Link's 4-beat grid, schedules pulses via `time_at_beat`, and forwards `0xF8`/`0xFA`/`0xFC` to the DrumBrute. Pressing physical **Play/Pause** (`MMC 06 02` / Ch 1 `CC 54`) or **Stop** (`MMC 06 01` / Ch 1 `CC 51`) on the DrumBrute (with `Transports = Both`) starts or stops both `drumbrute-mcp` and global Ableton Link transport.
4. Use `-10ms` / `+10ms` in the Web UI (or `nudge_ms` in MCP) to compensate for any USB-MIDI vs audio-interface latency offset (`±250 ms`).

## 4. Pause/Continue, Tap Tempo & OSC Sync Out

- **Pause / Continue (`0xFB`):** Pausing holds `step_index`, `bar`, and per-voice polyrhythm counters in place; Continue resumes on the next step without resetting to bar 1.
- **Tap Tempo:** Available from the Web UI and MCP (`transport` `action: "tap_tempo"`), respecting the synced DrumBrute Tap Tempo window (`0x4112`, 2–4 taps) and resetting stale taps automatically.
- **UDP OSC Sync (`--osc-target <HOST:PORT>`):** Runs alongside any clock mode (IPv4 or IPv6), emitting `/drumbrute/transport`, `/drumbrute/bar`, `/drumbrute/step`, `/drumbrute/hit/<voice>`, and `/drumbrute/hit` on every play start (including Bar 0, Step 0), hit, and bar/step advance without blocking the 24 PPQN MIDI thread.
