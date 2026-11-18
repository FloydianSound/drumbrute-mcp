# Arturia DrumBrute Hardware & MIDI Mapping Capability Reference

This document captures what controls on the **Original Arturia DrumBrute** can emit MIDI, which settings are gated by Arturia **MIDI Control Center (MCC)**, which controls are purely analog (so you don't waste time testing them), and what `drumbrute-mcp` currently consumes.

---

## 1. Verified Host & USB Hardware Baseline

Observed on Linux USB / ALSA (`lsusb -v`, `amidi -l`, `aconnect -l`, live `aseqdump`):

- **USB Device:** `1c75:0501` (`Arturia Arturia DrumBrute`), full-speed USB
- **ALSA Ports:** `24:0` / `hw:2,0,0` (`Arturia DrumBrute MIDI 1`, bidirectional IO)
- **USB Interfaces:** Strictly class-compliant USB Audio Control (`1/1`) + USB MIDI Streaming (`1/3`, `EP 0x81 IN`, `EP 0x02 OUT`). There are **no** HID or vendor bulk endpoints—every external signal travels over standard MIDI.
- **SysEx Identity Reply:** Sending Universal Device Inquiry (`F0 7E 7F 06 01 F7`) returned:
  ```text
  F0 7E 7F 06 02 00 20 6B 05 00 01 01 00 01 02 01 F7
  ```
  (`00 20 6B` = Arturia manufacturer ID, `05 00` / `01 01` = Original DrumBrute, version bytes `00 01 02 01`).
- **Observed Transport Stop:** Emits MIDI Real-Time Stop (`0xFC`) plus MMC SysEx (`F0 7F 7F 06 01 F7`).

---

## 2. Controls That CAN Emit MIDI (Worth Mapping / Capturing)

| Hardware Control | MIDI Output Capability | MCC / Firmware Notes | Potential `drumbrute-mcp` Action |
| :--- | :--- | :--- | :--- |
| **12 Drum Pads** (17 voices via Bank/Shift) | **Note On / Note Off** (default Ch 10, notes `36–52`) + **Channel/Poly Pressure** | Can be toggled (`Local Control` / `Pads send MIDI`) and remapped in Arturia MCC. | Live hit auditioning, 1-bar MIDI step capture/overdub, or mode-switched pattern/mute triggers. |
| **Transport (`Play`, `Stop`, `Record`)** | **Real-Time** (`0xFA` Start, `0xFB` Continue, `0xFC` Stop, `0xF8` Clock) and/or **MMC SysEx** (`F0 7F 7F 06 ...`) | Transport mode (`MIDI`, `MMC`, `Both`, or `Off`) configured in MCC. | Sync AI sequencer transport & Push `Record` to arm live pad capture. |
| **Roller / Looper Touch Strip** | **MIDI CC** with 5 discrete zones: `0–24` (Off → `0`), `25–49` (`1/4` → `25`), `50–74` (`1/8` → `50`), `75–99` (`1/16` → `75`), `100–127` (`1/32` → `100`) | **Off / unassigned by default** until assigned a CC number on the Global MIDI channel in Arturia MCC. | Hardware-triggered AI stutter/ratchet/fill bursts over MIDI sequences. |
| **Tempo / Rate Knob** | **MIDI Clock (`0xF8`) rate** while hardware transport is running (with **Sync = Internal**) | Already supported via `--clock-source drumbrute`. | Drives AI sequencer BPM + pushes smoothed BPM to Ableton Link. |
| **Pattern / Bank (`Bank` + `1–16`)** | Externally *receives* `CC 0` (Bank A–D) + `Program Change` (`0–15`, ignored in Song mode). Outgoing PC/CC on press **needs 1-pass live verification** per current MCC config. | Verify once with `aseqdump` whether current firmware/MCC emits PC/CC/nothing. | Switch stored AI presets/grooves from hardware buttons. |

---

## 3. Controls Requiring Live Press Verification (Likely Internal-Only or MCC-Dependent)

When `drumbrute-mcp` sequences notes into the DrumBrute over USB MIDI, buttons targeting the **internal hardware sequencer** do not automatically transform incoming USB MIDI notes—which is why they can appear to "do nothing":

- **Performance & Sequencer Buttons:** `Mute`, `Solo`, `Step Repeat`, `Swing`, `Randomness`, `Accent`, `Polyrhythm`, `Last Step`, `Step 1–16`, `1–16 / 17–32 / 33–48 / 49–64`, `Song`, `Metronome`, `Tap Tempo`, `Shift`, `Save / Copy / Erase`.
- **Expected behavior:** Most operate purely inside the DrumBrute's internal sequencer and emit **no MIDI**, though certain firmware/MCC modes may emit Notes, CCs, or Arturia SysEx (`F0 00 20 6B ...`). One quick press-pass against `aseqdump` separates any hidden emitters from silent internal buttons so `drumbrute-mcp` only emulates what cannot be read directly.

---

## 4. Controls That NEVER Emit MIDI (Skip Pressing)

You do **not** need to sweep or press these during capture—they are 100% analog circuits or hardware-local switching:

- **All 17 Voice Sound-Shaping Pots:** Pitch, Decay, Sweep, Level, Distortion, Snap, Tone, Accent/Level trims across all analog voices. *(Zero MIDI out or in; they still shape live audio triggered by `drumbrute-mcp`.)*
- **Master Output Section:** **Steiner-Parker Filter** (Cutoff, Resonance, LP/HP switch), **Master Volume**, **Mix**, and **Headphone Mix/Level**. *(Zero MIDI.)*
- **Hardware Clock Selector (`Sync`):** Int / USB / MIDI / Clock physical switch (changes clock routing, emits no control event).

---

## 5. Current `drumbrute-mcp` Input Coverage (`src/midi.rs`)

Right now, `MidirInput::connect` in `src/midi.rs` **only** parses MIDI Real-Time timing/transport bytes:

- `0xF8` (Clock Pulse)
- `0xFA` (Start)
- `0xFB` (Continue)
- `0xFC` (Stop)

All **Notes (`0x80`/`0x90`)**, **Control Changes (`0xB0`)**, **Program Changes (`0xC0`)**, **Aftertouch (`0xA0`/`0xD0`)**, and **SysEx / MMC (`0xF0 ... 0xF7`)** incoming from the DrumBrute are currently ignored until wired into `SequencerHandle`.

---

## 6. Live Capture Results (`aseqdump -p 24:0`, Verified)

Captured directly from the connected unit on **MIDI Channel 10** (`0`-indexed `9`):

- **Transport & Record (both MIDI Real-Time and MMC SysEx active):**
  - `Play` (from Stopped): `0xFA` (Start) + MMC Play (`F0 7F 7F 06 02 F7`)
  - `Pause` (1st `Stop` press while playing): MMC Pause (`F0 7F 7F 06 09 F7`) + `0xFC` (Stop)
  - `Play` (from Pause): `0xFB` (Continue) + MMC Play (`F0 7F 7F 06 02 F7`)
  - `Stop` (full stop): MMC Stop (`F0 7F 7F 06 01 F7`) + `0xFC` (Stop)
  - `Record`: On = MMC Record Strobe (`F0 7F 7F 06 06 F7`), Off = MMC Record Exit (`F0 7F 7F 06 07 F7`)
- **17 Voice / 12 Physical Pad Verification (`36–52` complete):**
  - Pad 1 (`Kick 1`): **`36`** *(restored from custom `51` via `0x4130 = 0x24`; originally verified in both Pattern & Song modes)*
  - Pad 2 (`Kick 2`): **`37`** *(restored from custom `58` via `0x4131 = 0x25`; originally verified in both Pattern & Song modes)*
  - Pad 3 (`Snare`): **`38`**, Pad 4 (`Clap`): **`39`**
  - Pad 5 (`Rim` / `Claves` `Type`): **`40`** / **`41`**
  - Pad 6 (`Closed Hat`): **`42`**, Pad 7 (`Open Hat`): **`43`**
  - Pad 8 (`Conga H` / `Tom H` `Type`): **`44`** / **`45`**
  - Pad 9 (`Conga L` / `Tom L` `Type`): **`46`** / **`47`**
  - Pad 10 (`Cymbal` / `Rev Cymb` `Type`): **`48`** / **`49`**
  - Pad 11 (`Maracas` / `Tambourine` `Type`): **`50`** / **`51`**
  - Pad 12 (`Zap`): **`52`**
- **Roller / Looper Touch Strip (after enabling `0x412b` `MIDI Send = On`):**
  - Transmits on **MIDI Channel 10** (`0`-indexed `9`), **Controller `9`** (`0x4125 = 0x09`) with exact quantized step values:
    - **`25`** (`1/4`), **`50`** (`1/8`), **`75`** (`1/16`), **`100`** (`1/32`), and **`0`** on release (`Off`)
- **Controls Confirmed Silent Over USB MIDI:**
  - The 5 **`Type`** toggle buttons, **`Mute`**, **`Solo`**, **`Shift`**, **`Metronome`**, **`Bank` / `Pattern`**, **`Step Repeat`**, **`Swing`**, **`Randomness`**, and Mode selector buttons (including Song mode) emitted **zero MIDI** (no Notes, CCs, Program Changes, or SysEx). *(Note: DrumBrute still **receives** incoming `CC 0` + `Program Change` for Bank/Pattern switches externally.)*

---

## 7. Firmware `v1.2.1.0` & Live SysEx Parameter Map (`0x41`)

- **Firmware Version:** Universal Device Inquiry bytes `00 01 02 01` correspond to **v1.2.1.0** (the latest official Original DrumBrute firmware, which added Touch Strip CC send/receive, independent USB/DIN routing, and Song Position Pointer `SPP` fixes).
- **Arturia Read/Write SysEx Format:**
  - Read: `F0 00 20 6B 7F 42 01 00 <page> <param> F7` (returns `02 00 <page> <param> <val>` + `1C 00`)
  - Write: `F0 00 20 6B 7F 42 02 00 <page> <param> <val> F7`
- **Live Drum Map Readout (`page = 0x41`, `param = 0x30..0x40`):**
  - `0x30` (`Kick 1`) = restored to factory **`0x24` (`36`)** via SysEx readback (was custom `51` / `0x33`)
  - `0x31` (`Kick 2`) = restored to factory **`0x25` (`37`)** via SysEx readback (was custom `58` / `0x3A`)
  - `0x32..0x40` (voices 3–17) = `0x26..0x34` (`38..52`, factory sequential defaults)
- **Decoded `0x41` Device Settings (via `soyersoyer/sysex-controls` UI schema):**
  - `0x4101`: Local Control (`0x01` = On)
  - `0x4106`: Keyboard / MIDI Channel (`0x09` = Ch 10)
  - `0x4110` / `0x4111`: Clock In/Out (`0x02` = 24PPQ), Auto-sync (`0x00` = Off)
  - `0x4112` / `0x4113` / `0x4116`: Tap Tempo (`4`), Global BPM (`On`), Wait to Load Pattern (`On`)
  - `0x4117` / `0x4121`: Sequencer sends MIDI (`0x01` = USB & MIDI), Pads send MIDI (`0x01` = USB & MIDI)
  - `0x4120`: Accent Velocity Threshold (`0x6E` = `110`)
  - `0x4122` / `0x4123` / `0x4124`: Metronome (`1/4`), Pause mode (`From current`), Next bank (`Then pattern`)
  - `0x4153` / `0x412b` / `0x4125`: Roller Mode (`0x00` = Looper), Roller MIDI Send (`0x01` = **On**, toggled from `Off` via `sysex-controls`), Roller CC (`0x09` = **CC 9**)
  - `0x4150` / `0x4151` / `0x4152`: Vegas Mode (`Off`), Step Repeat Randomizer (`Off`), Step Repeat Probability (`0x64` = `100%`)
  - `0x4160`: Transport Mode (`0x02` = **MMC**; `0` Off, `1` MIDI, `2` MMC, `3` Both)
  - `0x4161`/`0x4164`, `0x4162`/`0x4165`, `0x4163`/`0x4166`: Stop (`Ch 1, CC 51`), Rec (`Ch 1, CC 50`), Play (`Ch 1, CC 54`)
- **Linux Tooling:** [`soyersoyer/sysex-controls`](https://github.com/soyersoyer/sysex-controls) (installed locally to `~/.local/bin/sysex-controls`, also supports Akai MPK/MPD controllers; does not manage pattern banks or firmware updates).
