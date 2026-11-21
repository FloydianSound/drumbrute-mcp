# drumbrute-mcp

Single-binary **Arturia DrumBrute (Original)** real-time MIDI sequencer, **MCP server** (`stdio` + Streamable HTTP), and **mobile/DJ web controller** designed to run alongside **Traktor Pro 4 + Kontrol S8** and local LLMs (Ollama / LM Studio).

## Quickstart (Dev / Dry-Run on Linux)

```bash
cargo test
cargo run -- --dry-run --bpm 128 --autostart
```

Open `http://127.0.0.1:8765/` in a browser for the DJ Web UI, or send MCP JSON-RPC 2.0 requests to `POST http://127.0.0.1:8765/mcp`.

## Command & Flag Index

Run `drumbrute-mcp --help` for full parser-driven options:
- `--list-ports` — List detected USB/DIN MIDI output and input ports and exit.
- `--midi-port <NAME>` — Connect to a MIDI output port matching `<NAME>` (default: auto-match `DrumBrute`).
- `--midi-in-port <NAME>` — MIDI input port for hardware controls & `--clock-source drumbrute` (default: `--midi-port` or `DrumBrute`).
- `--clock-source <internal|link|drumbrute>` — Clock master: `internal` timer (default), `link` (Ableton Link / Traktor Pro 4), or `drumbrute` (hardware Tempo knob drives AI sequencer + pushes BPM to Ableton Link).
- `--send-clock` — Send MIDI Clock (`0xF8`) and Start/Stop out to DrumBrute (ignored in `drumbrute` clock mode to prevent clock loops).
- `--dry-run` — Simulate MIDI output without hardware connected.
- `--bpm <BPM>` — Initial tempo (`40.0`–`240.0`, default `128.0`).
- `--autostart` — Begin playback immediately on launch.
- `--listen <ADDR>` — Bind address for Phone Web UI & HTTP MCP (default `0.0.0.0:8765`).
- `--llm-url <URL>` — OpenAI-compatible / Ollama chat completions endpoint (e.g. `http://workstation:11434/v1/chat/completions`).
- `--llm-model <MODEL>` — Model name passed to `--llm-url`.
- `--drum-map <PATH>` — Optional JSON file overriding default DrumBrute MIDI channel/note numbers.
- `--patterns-file <PATH>` — JSON file for saving and loading Web UI drum patterns (default `drumbrute-patterns.json`, env `DRUMBRUTE_PATTERNS_FILE`).
- `--osc-target <HOST:PORT>` — Optional UDP OSC target (e.g. `127.0.0.1:7000`, env `DRUMBRUTE_OSC_TARGET`) for `/drumbrute/hit/<voice>`, `/drumbrute/hit`, `/drumbrute/bar`, `/drumbrute/step`, and `/drumbrute/transport` triggers.
- `--mcp-stdio` — Run MCP JSON-RPC 2.0 over stdin/stdout for desktop MCP clients.

## Documentation

- [Clock Modes & Ableton Link Sync](docs/clock-and-link.md) — `internal` / `link` / `drumbrute` clock modes, hardware Sync settings, and jitter smoothing.
- [DrumBrute MIDI Map, Pattern Notation & MCP API](docs/midi-and-mcp.md) — 17-voice note map, `X/x/o/.` step notation, transitions, HTTP endpoints, and MCP JSON-RPC 2.0 tools.
- [Hardware & MIDI Mapping Capability Reference](docs/hardware-midi-map.md) — What DrumBrute controls emit MIDI, MCC-gated controls, analog-only pots to skip, and current `MidirInput` coverage.

## Ableton Link & Hardware Clock Modes

- **DrumBrute Tempo Knob → AI Sequencer + Ableton Link (`--clock-source drumbrute`)**:
  Set DrumBrute **Sync** to **Internal**. Turning the DrumBrute's Rate/Tempo knob (`0xF8`) and pressing physical **Play/Stop** locks the AI sequencer and pushes smoothed BPM + Start/Stop into Ableton Link for Traktor Pro 4 / Resolume.
- **Traktor Pro 4 / Ableton Link → AI Sequencer + DrumBrute (`--clock-source link --send-clock`)**:
  Set DrumBrute **Sync** to **USB**. `drumbrute-mcp` joins Link with Start/Stop sync enabled, snaps to Link's 4-beat bar phase, and forwards `0xF8`/`0xFA`/`0xFC` to the DrumBrute (and responds to DrumBrute `Transports = Both` Play/Stop CCs `54`/`51` & MMC).
- **Hardware Performance & Built-In MCC / SysEx Controls (Active in All Clock Modes):**
  Pressing **● Record** (`MMC 06 06`/`06 07`) arms live half-step quantized 17-voice pad overdubbing (`36–52`), and swiping the **Roller** strip (`CC 9`, or synced `0x4125`) triggers live quantized stutters (`1/4`–`1/32`) with optional **`TX→HW`** forwarding to the DrumBrute's hardware looper. The Web UI (`http://127.0.0.1:8765/`, served from split embedded `src/ui/{index.html,style.css,synth.js,app.js}` with zero external build tools) streams real-time SSE state updates (`GET /api/events`) and offers a 1-click toggle between a **Full Overhead Hardware Chassis** (walnut wood cheeks, brushed metal, SVG 7-segment BPM display, pointer-captured rotary knobs, Y-axis velocity pads, `Bank`/`Ptrn`/`Song`/`Step`/`Last Step`/`Shift` panel modes, and **`ANALOG · PATCH SHEET`** voice/filter knob recall with cyan ghost markers) and a **Compact Live Gig Deck** (`>= 44px` touch targets), plus an opt-in **`🔊 Local Preview`** toggle (OFF by default to prevent doubling hardware audio) that synthesizes all 17 analog voices, Metronome, and real-time Steiner-Parker filter sweeps offline via Web Audio API (`--dry-run` / travel without hardware). It includes full **Sequencer Performance Parity** (**Swing** `50–75%` global & per-voice, **Randomness** `0–100%`, **Polyrhythm / Last Step** `1–64`, **Time Divisions** `1/8`–`1/32` & triplets, **Step Repeat** `1–4` hold strip, **Pause/Continue** `0xFB`, **Tap Tempo**, **Solo** + `Shift: Clear`, **Accent Paint**, **Erase Voice**, and **Copy Bar**), `16/32/48/64` step pages with Auto-Follow, Bank `A–D × 16` presets + **Song Chain Builder**, and a full **43-register bidirectional Arturia `0x41` SysEx MCC panel** (`Sync All`, live firmware inquiry, auto-syncing `DrumMap`, MIDI channel, and Roller CC) so Linux and Windows 11 work standalone without Arturia MCC.

## MCP Tools

- `get_state` — Current BPM, bar/step, active pattern (`X`/`x`/`o`/`.`), muted/soloed voices, swing/randomness/polyrhythm/time division, and all 17 DrumBrute voices.
- `queue_pattern` — Queue a new beat with bar-quantized transitions (`immediate`, `next_bar`, `fill_1bar`, `morph_4bars`), `replace`/`layer` modes, and optional `swing`, `randomness`, `time_division`, `polyrhythm`, and `voice_lengths`.
- `transport` — `play`, `pause`, `stop`, `set_bpm`, `tap_tempo`, `nudge_ms` (manual phase beatmatch), and `revert` (undo to previous beat).
- `mute_voices` — Live mute/unmute and solo/unsolo per voice (`mute`, `unmute`, `clear_all`, `solo`, `unsolo`, `clear_solo`).
- `list_library` — List all saved pattern presets and Song Chains.
- `load_preset` — Recall a saved pattern preset by name (`transition`, `apply_bpm`, `sync_hardware`).
- `song_mode` — Start (`play`) or `stop` a saved multi-pattern Song Chain.

## Optional: Running a Local LLM Directly on the DJ PC

By default, point `--llm-url` at your bedroom workstation over Ethernet (zero Python or GPU load on the DJ PC). If you later want to run a small local model directly on the DJ PC:
1. Install **Ollama** or **LM Studio** on Windows 11 (standalone installers, no Python needed), **or**
2. *(Optional Python path)* Install Python 3.11+ with `llama-cpp-python[server]` or `vllm` and point `--llm-url` at `http://127.0.0.1:8000/v1/chat/completions`.

## Windows 11 Hardware Deployment (Next Phase)

1. Download `drumbrute-mcp.exe` from the **Windows Build** GitHub Actions artifact (built automatically via [`.github/workflows/windows-build.yml`](.github/workflows/windows-build.yml) on every push to `main`), or build locally on Windows (`cargo build --release`).
2. Plug DrumBrute into the DJ PC via USB (or USB-MIDI adapter) and verify with `drumbrute-mcp.exe --list-ports`.
3. Launch `drumbrute-mcp.exe --llm-url http://<workstation-ip>:11434/v1/chat/completions --llm-model <model>`.
4. Open `http://<dj-pc-ip>:8765/` on your phone or connect your workstation MCP client to `http://<dj-pc-ip>:8765/mcp`.
