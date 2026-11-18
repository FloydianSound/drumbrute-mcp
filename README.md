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
- `--mcp-stdio` — Run MCP JSON-RPC 2.0 over stdin/stdout for desktop MCP clients.

## Documentation

- [Clock Modes & Ableton Link Sync](docs/clock-and-link.md) — `internal` / `link` / `drumbrute` clock modes, hardware Sync settings, and jitter smoothing.
- [DrumBrute MIDI Map, Pattern Notation & MCP API](docs/midi-and-mcp.md) — 17-voice note map, `X/x/o/.` step notation, transitions, HTTP endpoints, and MCP JSON-RPC 2.0 tools.
- [Hardware & MIDI Mapping Capability Reference](docs/hardware-midi-map.md) — What DrumBrute controls emit MIDI, MCC-gated controls, analog-only pots to skip, and current `MidirInput` coverage.

## Ableton Link & Hardware Clock Modes

- **DrumBrute Tempo Knob → AI Sequencer + Ableton Link (`--clock-source drumbrute`)**:
  Set DrumBrute **Sync** to **Internal**. Turning the DrumBrute's Rate/Tempo knob (`0xF8`) locks the AI sequencer and pushes smoothed BPM into Ableton Link for Traktor Pro 4 / Resolume.
- **Traktor Pro 4 / Ableton Link → AI Sequencer + DrumBrute (`--clock-source link --send-clock`)**:
  Set DrumBrute **Sync** to **USB**. `drumbrute-mcp` locks to Link's BPM and 4-beat bar phase, and forwards `0xF8` clock to the DrumBrute.

## MCP Tools

- `get_state` — Current BPM, bar/step, active pattern (`X`/`x`/`o`/`.`), muted voices, and all 17 DrumBrute voices.
- `queue_pattern` — Queue a new beat with bar-quantized transitions (`immediate`, `next_bar`, `fill_1bar`, `morph_4bars`) and `replace`/`layer` modes.
- `transport` — `play`, `pause`, `stop`, `set_bpm`, `nudge_ms` (manual phase beatmatch), and `revert` (undo to previous beat).
- `mute_voices` — Live mute/unmute per voice.

## Optional: Running a Local LLM Directly on the DJ PC

By default, point `--llm-url` at your bedroom workstation over Ethernet (zero Python or GPU load on the DJ PC). If you later want to run a small local model directly on the DJ PC:
1. Install **Ollama** or **LM Studio** on Windows 11 (standalone installers, no Python needed), **or**
2. *(Optional Python path)* Install Python 3.11+ with `llama-cpp-python[server]` or `vllm` and point `--llm-url` at `http://127.0.0.1:8000/v1/chat/completions`.

## Windows 11 Hardware Deployment (Next Phase)

1. Build on Windows (`cargo build --release`) or cross-compile to `x86_64-pc-windows-gnu`.
2. Plug DrumBrute into the DJ PC via USB (or USB-MIDI adapter) and verify with `drumbrute-mcp.exe --list-ports`.
3. Launch `drumbrute-mcp.exe --llm-url http://<workstation-ip>:11434/v1/chat/completions --llm-model <model>`.
4. Open `http://<dj-pc-ip>:8765/` on your phone or connect your workstation MCP client to `http://<dj-pc-ip>:8765/mcp`.
