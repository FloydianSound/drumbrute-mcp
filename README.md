# drumbrute-mcp

Single-binary **Arturia DrumBrute (Original)** real-time MIDI sequencer, **MCP server** (`stdio` + Streamable HTTP), **UDP OSC visual trigger bridge**, and **mobile/DJ web controller** designed to run alongside **Traktor Pro 4 + Kontrol S8**, **Resolume / VJ-Link**, and local LLMs (Ollama / LM Studio).

## Quickstart (Dev / Dry-Run on Linux)

```bash
cargo test
cargo run -- --dry-run --bpm 128 --autostart
```

Open `http://127.0.0.1:8765/` in a browser for the DJ Web UI, or send MCP JSON-RPC 2.0 requests to `POST http://127.0.0.1:8765/mcp`.

## Key Features

- **3 Clock Modes + Ableton Link Sync:** `internal`, `link` (follows Traktor Pro 4 / Ableton Link with Start/Stop Sync + 4-beat phase snap), and `drumbrute` (hardware Tempo knob & Play/Stop drive the AI sequencer and push smoothed BPM to Ableton Link). Runtime switching in the Web UI preserves active Link transport.
- **Full Sequencer Performance Parity:** `16/32/48/64` step pages with Auto-Follow, **Swing** (`50–75%` global & per-voice), **Randomness** (`0–100%` global & per-voice), **Polyrhythm / Last Step** (`1–64` per voice), **Time Divisions** (`1/8`–`1/32` & triplets), **Step Repeat** (`1–4` hold strip), **Pause/Continue** (`0xFB`), **Tap Tempo**, **Solo/Mute** (`Shift: Clear`), **Accent Paint**, **Erase Voice**, **Copy Bar**, live **● Record** pad overdubbing, and **Roller** stutters (`1/4`–`1/32`, optional `TX→HW`).
- **Interactive Hardware Chassis + Compact Live Gig Deck:** Zero-build embedded Web UI (`src/ui/{index.html,style.css,synth.js,app.js}`) with real-time SSE (`GET /api/events`), 1-click switch between the full overhead DrumBrute chassis (walnut cheeks, SVG 7-segment BPM, pointer-captured knobs, Y-axis velocity pads, `ANALOG · PATCH SHEET` recall with cyan ghost markers) and touch-friendly Gig Deck (`>= 44px` targets).
- **Opt-In Offline Audio Preview (`🔊 Local Preview`):** Synthesizes all 17 analog DrumBrute voices, Metronome, and real-time Steiner-Parker filter sweeps in the browser via Web Audio API (`--dry-run` / travel without hardware; OFF by default to prevent doubling hardware audio).
- **Standalone 43-Register Arturia `0x41` SysEx MCC Panel:** Bidirectional read/write (`Sync All`, firmware inquiry, auto-syncing `DrumMap`, MIDI channel, and Roller CC) plus hardware Bank/Pattern (`CC 0 + PC`) and Song (`0xF3`) recall — zero dependency on Arturia MIDI Control Center on Linux or Windows 11.
- **Pattern Library, Song Chains & Portable Set Backup:** Bank `A–D × 16` presets with atomic Bank/Slot deduplication, multi-bar **Song Chain Builder**, and 1-click **⬇ Export / ⬆ Import** JSON backup (`GET /api/library/export`, `POST /api/library/import`).
- **Local LLM Beat Prompting & 7 MCP Tools:** Prompt Ollama / LM Studio (`--llm-url`, `--llm-model`) with automatic voice-alias normalization (`kick`→`kick1`, `hihat`→`hat_closed`, `fm_drum`→`zap`) or control full live sets from AI clients via `--mcp-stdio` / `POST /mcp`.
- **UDP OSC Visual Trigger Bridge (`--osc-target`):** Streams `/drumbrute/hit/<voice>`, `/drumbrute/hit`, `/drumbrute/bar`, `/drumbrute/step`, and `/drumbrute/transport` over IPv4 or IPv6 UDP to Resolume, `VJ-Link`, or custom stage visualizers with zero external crates.

## Command & Flag Index

Run `drumbrute-mcp --help` for full parser-driven options:
- `--list-ports` — List detected USB/DIN MIDI output and input ports and exit.
- `--midi-port <NAME>` — Connect to a MIDI output port matching `<NAME>` (default: auto-match `DrumBrute`, env `DRUMBRUTE_MIDI_PORT`).
- `--midi-in-port <NAME>` — MIDI input port for hardware controls & `--clock-source drumbrute` (default: `--midi-port` or `DrumBrute`, env `DRUMBRUTE_MIDI_IN_PORT`).
- `--clock-source <internal|link|drumbrute>` — Clock master: `internal` timer (default), `link` (Ableton Link / Traktor Pro 4), or `drumbrute` (hardware Tempo knob drives AI sequencer + pushes BPM to Ableton Link, env `DRUMBRUTE_CLOCK_SOURCE`).
- `--send-clock` — Send MIDI Clock (`0xF8`) and Start/Stop out to DrumBrute (ignored in `drumbrute` clock mode to prevent clock loops).
- `--dry-run` — Simulate MIDI output without hardware connected.
- `--bpm <BPM>` — Initial tempo (`40.0`–`240.0`, default `128.0`).
- `--autostart` — Begin playback immediately on launch.
- `--listen <ADDR>` — Bind address for Phone Web UI & HTTP MCP (default `0.0.0.0:8765`, env `DRUMBRUTE_LISTEN`).
- `--llm-url <URL>` — OpenAI-compatible / Ollama chat completions endpoint (default `http://127.0.0.1:11434/v1/chat/completions`, env `DRUMBRUTE_LLM_URL`).
- `--llm-model <MODEL>` — Model name passed to `--llm-url` (default `gemma4:e4b`, env `DRUMBRUTE_LLM_MODEL`).
- `--drum-map <PATH>` — Optional JSON file overriding default DrumBrute MIDI channel/note numbers.
- `--patterns-file <PATH>` — JSON file for saving and loading Web UI drum patterns & Song Chains (default `drumbrute-patterns.json`, env `DRUMBRUTE_PATTERNS_FILE`).
- `--osc-target <HOST:PORT>` — Optional IPv4/IPv6 UDP OSC target (e.g. `127.0.0.1:7000`, env `DRUMBRUTE_OSC_TARGET`) for `/drumbrute/hit/<voice>`, `/drumbrute/hit`, `/drumbrute/bar`, `/drumbrute/step`, and `/drumbrute/transport` triggers.
- `--mcp-stdio` — Run MCP JSON-RPC 2.0 over stdin/stdout for desktop MCP clients.

## Documentation

- [Clock Modes & Ableton Link Sync](docs/clock-and-link.md) — `internal` / `link` / `drumbrute` clock modes, hardware Sync settings, Pause/Continue, and jitter smoothing.
- [DrumBrute MIDI Map, Pattern Notation & MCP API](docs/midi-and-mcp.md) — 17-voice note map, `X/x/o/.` step notation, transitions, HTTP/Backup endpoints, MCP JSON-RPC 2.0 tools, and UDP OSC schema.
- [Hardware & MIDI Mapping Capability Reference](docs/hardware-midi-map.md) — What DrumBrute controls emit MIDI, MCC-gated controls, analog-only pots to skip, and `MidirInput` coverage.
- [Changelog](CHANGELOG.md) — Release notes and version history.

## MCP Tools

- `get_state` — Current BPM, bar/step, active pattern (`X`/`x`/`o`/`.`), muted/soloed voices, swing/randomness/polyrhythm/time division, and all 17 DrumBrute voices.
- `queue_pattern` — Queue a new beat with bar-quantized transitions (`immediate`, `next_bar`, `fill_1bar`, `morph_4bars`), `replace`/`layer` modes, and optional `bpm`, `swing`, `randomness`, `time_division`, `polyrhythm`, and `voice_lengths`.
- `transport` — `play`, `pause`, `stop`, `set_bpm`, `tap_tempo`, `nudge_ms` (manual phase beatmatch), and `revert` (undo to previous beat).
- `mute_voices` — Live mute/unmute and solo/unsolo per voice (`mute`, `unmute`, `clear_all`, `solo`, `unsolo`, `clear_solo`).
- `list_library` — List all saved pattern presets and Song Chains.
- `load_preset` — Recall a saved pattern preset by name (`transition`, `apply_bpm`, `sync_hardware`).
- `song_mode` — Start (`play`) or `stop` a saved multi-pattern Song Chain.

## Optional: Running a Local LLM Directly on the DJ PC

By default, point `--llm-url` at your workstation over Ethernet (zero Python or GPU load on the DJ PC). If you later want to run a small local model directly on the DJ PC:
1. Install **Ollama** or **LM Studio** on Windows 11 (standalone installers, no Python needed), **or**
2. *(Optional Python path)* Install Python 3.11+ with `llama-cpp-python[server]` or `vllm` and point `--llm-url` at `http://127.0.0.1:8000/v1/chat/completions`.

## Windows 11 & Linux Release Deployment

1. Download `drumbrute-mcp-windows-x86_64.exe` (or `drumbrute-mcp-linux-x86_64`) from [GitHub Releases](../../releases), grab the latest **Build & Release** GitHub Actions artifact ([`.github/workflows/windows-build.yml`](.github/workflows/windows-build.yml)), or build locally (`cargo build --release`).
2. Plug the DrumBrute into the DJ PC via USB (or USB-MIDI adapter) and verify with `drumbrute-mcp.exe --list-ports`.
3. Launch `drumbrute-mcp.exe --clock-source link --send-clock --llm-url http://<workstation-ip>:11434/v1/chat/completions --llm-model gemma4:e4b --osc-target 127.0.0.1:7000`.
4. Open `http://<dj-pc-ip>:8765/` on your phone/tablet or connect your MCP client to `http://<dj-pc-ip>:8765/mcp`.

## License & Trademark Disclaimer

Licensed under **GNU GPL-2.0-or-later** (see [LICENSE](LICENSE)), required by the bundled Ableton Link dependency (`rusty_link`).

*Unofficial community tool — not affiliated with or endorsed by Arturia. Arturia® and DrumBrute® are trademarks of Arturia.*

## Support

If `drumbrute-mcp` saved you from hunting down MIDI Control Center or leveled up your live set, tips are always appreciated via [PayPal (`djfloydiansound@gmail.com`)](https://www.paypal.com/donate/?business=djfloydiansound%40gmail.com&no_recurring=0&currency_code=CAD).
