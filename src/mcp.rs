use crate::drumbrute::{Pattern, PatternMode, PatternStore, TimeDivision, TransitionMode, VOICES};
use crate::sequencer::SequencerHandle;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, Deserialize)]
pub struct JsonRpcRequest {
    #[allow(dead_code)]
    pub jsonrpc: Option<String>,
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Serialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
}

impl JsonRpcResponse {
    fn ok(id: Option<Value>, result: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: Some(result),
            error: None,
        }
    }

    fn err(id: Option<Value>, code: i32, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

pub fn handle_rpc(
    seq: &SequencerHandle,
    patterns: &Arc<Mutex<PatternStore>>,
    req: JsonRpcRequest,
) -> Option<JsonRpcResponse> {
    // Notifications have no id and expect no response.
    if req.id.is_none() && req.method.starts_with("notifications/") {
        return None;
    }

    let id = req.id.clone();
    let resp = match req.method.as_str() {
        "initialize" => JsonRpcResponse::ok(
            id,
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "drumbrute-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        ),
        "ping" => JsonRpcResponse::ok(id, json!({})),
        "tools/list" => JsonRpcResponse::ok(id, json!({ "tools": tool_definitions() })),
        "tools/call" => handle_tool_call(seq, patterns, id, &req.params),
        _ => JsonRpcResponse::err(id, -32601, format!("method not found: {}", req.method)),
    };
    Some(resp)
}

fn handle_tool_call(
    seq: &SequencerHandle,
    patterns: &Arc<Mutex<PatternStore>>,
    id: Option<Value>,
    params: &Value,
) -> JsonRpcResponse {
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

    let result = match name {
        "get_state" => {
            let snap = seq.snapshot();
            let voices: Vec<&str> = VOICES.iter().map(|&(n, _)| n).collect();
            Ok(json!({
                "state": snap,
                "available_voices": voices,
                "notation_legend": "X=accent(120), x=normal(90), o=ghost(45), .=rest"
            }))
        }
        "queue_pattern" => exec_queue_pattern(seq, &args),
        "transport" => exec_transport(seq, &args),
        "mute_voices" => exec_mute_voices(seq, &args),
        "list_library" => exec_list_library(patterns),
        "load_preset" => exec_load_preset(seq, patterns, &args),
        "song_mode" => exec_song_mode(seq, patterns, &args),
        _ => Err(format!("unknown tool: {name}")),
    };

    match result {
        Ok(val) => JsonRpcResponse::ok(
            id,
            json!({
                "content": [{
                    "type": "text",
                    "text": serde_json::to_string_pretty(&val).unwrap_or_default()
                }],
                "isError": false
            }),
        ),
        Err(msg) => JsonRpcResponse::ok(
            id,
            json!({
                "content": [{ "type": "text", "text": msg }],
                "isError": true
            }),
        ),
    }
}

fn exec_queue_pattern(seq: &SequencerHandle, args: &Value) -> Result<Value, String> {
    let name = args
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("ai_beat");
    let voices_val = args
        .get("voices")
        .ok_or_else(|| "missing required 'voices' object".to_string())?;
    let voices: BTreeMap<String, String> = serde_json::from_value(voices_val.clone())
        .map_err(|e| format!("invalid 'voices' map: {e}"))?;

    let steps = args
        .get("steps")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize);
    let transition: TransitionMode = args
        .get("transition")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(|e| format!("invalid 'transition': {e}"))?
        .unwrap_or(TransitionMode::NextBar);
    let mode: PatternMode = args
        .get("mode")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(|e| format!("invalid 'mode': {e}"))?
        .unwrap_or(PatternMode::Replace);

    let mut pattern = Pattern::from_notation(name, &voices, steps)?;
    if let Some(swing) = args.get("swing").and_then(|v| v.as_u64()) {
        pattern.swing = (swing as u8).clamp(50, 75);
    }
    if let Some(rand) = args.get("randomness").and_then(|v| v.as_u64()) {
        pattern.randomness = (rand as u8).min(100);
    }
    if let Some(div_val) = args.get("time_division") {
        pattern.time_division = serde_json::from_value::<TimeDivision>(div_val.clone())
            .map_err(|e| format!("invalid 'time_division': {e}"))?;
    }
    if let Some(poly) = args.get("polyrhythm").and_then(|v| v.as_bool()) {
        pattern.polyrhythm = poly;
    }
    if let Some(vl_val) = args.get("voice_lengths") {
        let vl: BTreeMap<String, usize> = serde_json::from_value(vl_val.clone())
            .map_err(|e| format!("invalid 'voice_lengths': {e}"))?;
        for (voice, len) in vl {
            pattern.set_voice_last_step(&voice, len)?;
        }
    }
    if let Some(bpm) = args.get("bpm").and_then(|v| v.as_f64()) {
        seq.set_bpm(bpm);
    }

    {
        let mut st = seq.state.lock().unwrap();
        st.queue_pattern(pattern, mode, transition);
    }
    seq.notify_state();

    Ok(json!({
        "status": "queued",
        "transition": transition,
        "mode": mode,
        "state": seq.snapshot()
    }))
}

fn exec_transport(seq: &SequencerHandle, args: &Value) -> Result<Value, String> {
    let action = args
        .get("action")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "missing 'action'".to_string())?;

    match action {
        "play" => seq.play(),
        "pause" => seq.pause(),
        "stop" => seq.stop(),
        "set_bpm" => {
            let bpm = args
                .get("bpm")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| "missing 'bpm'".to_string())?;
            seq.set_bpm(bpm);
        }
        "nudge_ms" => {
            let delta = args
                .get("delta_ms")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| "missing 'delta_ms'".to_string())?;
            seq.nudge_ms(delta);
        }
        "revert" => {
            {
                let mut st = seq.state.lock().unwrap();
                st.revert_pattern()?;
            }
            seq.notify_state();
        }
        "tap_tempo" => {
            let _ = seq.tap_tempo();
        }
        other => return Err(format!("unknown transport action: {other}")),
    }

    Ok(json!({ "state": seq.snapshot() }))
}

fn exec_mute_voices(seq: &SequencerHandle, args: &Value) -> Result<Value, String> {
    let mut st = seq.state.lock().unwrap();
    if args.get("clear_all").and_then(|v| v.as_bool()) == Some(true) {
        st.muted.clear();
    }
    if args.get("clear_solo").and_then(|v| v.as_bool()) == Some(true) {
        st.soloed.clear();
    }
    if let Some(arr) = args.get("mute").and_then(|v| v.as_array()) {
        for v in arr.iter().filter_map(|x| x.as_str()) {
            st.muted.insert(v.to_string());
        }
    }
    if let Some(arr) = args.get("unmute").and_then(|v| v.as_array()) {
        for v in arr.iter().filter_map(|x| x.as_str()) {
            st.muted.remove(v);
        }
    }
    if let Some(arr) = args.get("solo").and_then(|v| v.as_array()) {
        for v in arr.iter().filter_map(|x| x.as_str()) {
            st.soloed.insert(v.to_string());
        }
    }
    if let Some(arr) = args.get("unsolo").and_then(|v| v.as_array()) {
        for v in arr.iter().filter_map(|x| x.as_str()) {
            st.soloed.remove(v);
        }
    }
    drop(st);
    seq.notify_state();
    Ok(json!({ "state": seq.snapshot() }))
}

fn exec_list_library(patterns: &Arc<Mutex<PatternStore>>) -> Result<Value, String> {
    let store = patterns.lock().unwrap();
    let saved_patterns: Vec<Value> = store
        .list()
        .into_iter()
        .map(|p| {
            json!({
                "name": p.name,
                "bpm": p.bpm,
                "steps": p.steps,
                "bank": p.bank,
                "slot": p.slot
            })
        })
        .collect();
    let saved_songs: Vec<Value> = store
        .list_songs()
        .into_iter()
        .map(|s| {
            json!({
                "name": s.name,
                "loop_song": s.loop_song,
                "steps": s.steps.len()
            })
        })
        .collect();
    Ok(json!({
        "patterns": saved_patterns,
        "songs": saved_songs
    }))
}

fn exec_load_preset(
    seq: &SequencerHandle,
    patterns: &Arc<Mutex<PatternStore>>,
    args: &Value,
) -> Result<Value, String> {
    let name = args
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "missing required 'name'".to_string())?;
    let transition: TransitionMode = args
        .get("transition")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(|e| format!("invalid 'transition': {e}"))?
        .unwrap_or(TransitionMode::NextBar);
    let apply_bpm = args
        .get("apply_bpm")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let sync_hardware = args
        .get("sync_hardware")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let saved = patterns
        .lock()
        .unwrap()
        .get(name)
        .cloned()
        .ok_or_else(|| format!("pattern '{name}' not found"))?;
    let pattern = saved.to_pattern()?;
    if apply_bpm && let Some(bpm) = saved.bpm {
        seq.set_bpm(bpm);
    }
    if sync_hardware && let (Some(bank), Some(slot)) = (saved.bank, saved.slot) {
        let _ = seq.send_hardware_program(bank, slot);
    }
    {
        let mut st = seq.state.lock().unwrap();
        st.queue_pattern(pattern, PatternMode::Replace, transition);
        st.push_midi_log("MCP", format!("Load '{}' ({transition:?})", saved.name));
    }
    seq.notify_state();
    Ok(json!({
        "status": "loaded",
        "name": saved.name,
        "transition": transition,
        "state": seq.snapshot()
    }))
}

fn exec_song_mode(
    seq: &SequencerHandle,
    patterns: &Arc<Mutex<PatternStore>>,
    args: &Value,
) -> Result<Value, String> {
    let action = args
        .get("action")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "missing 'action'".to_string())?;
    match action {
        "play" => {
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing 'name' for song play".to_string())?;
            let store = patterns.lock().unwrap();
            let song = store
                .get_song(name)
                .cloned()
                .ok_or_else(|| format!("song '{name}' not found"))?;
            seq.start_song(&song, &store)?;
            Ok(json!({ "status": "playing_song", "name": song.name, "state": seq.snapshot() }))
        }
        "stop" => {
            seq.stop_song();
            Ok(json!({ "status": "stopped_song", "state": seq.snapshot() }))
        }
        other => Err(format!("unknown song_mode action: {other}")),
    }
}

pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "get_state",
            "description": "Get current DrumBrute sequencer BPM, bar/step position, active pattern in compact X/x/o/. notation, muted/soloed voices, swing/randomness/polyrhythm/time_division, and all 17 available DrumBrute voices.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "queue_pattern",
            "description": "Queue a new DrumBrute pattern using compact step strings (X=accent, x=normal, o=ghost, .=rest). Transitions quantize cleanly to bar boundaries for live DJing.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Short label for this groove" },
                    "voices": {
                        "type": "object",
                        "additionalProperties": { "type": "string" },
                        "description": "Map of DrumBrute voice name (e.g. kick1, snare, clap, hat_closed, hat_open, zap) to 16/32/64-char step string"
                    },
                    "steps": { "type": "integer", "enum": [16, 32, 48, 64] },
                    "transition": {
                        "type": "string",
                        "enum": ["immediate", "next_bar", "fill_1bar", "morph_4bars"],
                        "default": "next_bar"
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["replace", "layer"],
                        "default": "replace"
                    },
                    "bpm": { "type": "number", "description": "Optional BPM update (40-240)" },
                    "swing": { "type": "integer", "minimum": 50, "maximum": 75 },
                    "randomness": { "type": "integer", "minimum": 0, "maximum": 100 },
                    "time_division": {
                        "type": "string",
                        "enum": ["eighth", "eighth_triplet", "sixteenth", "sixteenth_triplet", "thirty_second"]
                    },
                    "polyrhythm": { "type": "boolean" },
                    "voice_lengths": {
                        "type": "object",
                        "additionalProperties": { "type": "integer", "minimum": 1, "maximum": 64 }
                    }
                },
                "required": ["voices"]
            }
        },
        {
            "name": "transport",
            "description": "Control sequencer playback, pause/continue, BPM, tap tempo, phase nudge (for beatmatching), or revert to the previous pattern.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["play", "pause", "stop", "set_bpm", "nudge_ms", "revert", "tap_tempo"] },
                    "bpm": { "type": "number" },
                    "delta_ms": { "type": "integer" }
                },
                "required": ["action"]
            }
        },
        {
            "name": "mute_voices",
            "description": "Mute, unmute, solo, or unsolo individual DrumBrute voices live without changing the pattern.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mute": { "type": "array", "items": { "type": "string" } },
                    "unmute": { "type": "array", "items": { "type": "string" } },
                    "clear_all": { "type": "boolean" },
                    "solo": { "type": "array", "items": { "type": "string" } },
                    "unsolo": { "type": "array", "items": { "type": "string" } },
                    "clear_solo": { "type": "boolean" }
                }
            }
        },
        {
            "name": "list_library",
            "description": "List all saved DrumBrute pattern presets and Song Chains in the library.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "load_preset",
            "description": "Load a saved pattern preset by name from the library with optional bar-quantized transition, BPM recall, and hardware Bank/Pattern Program Change sync.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "transition": {
                        "type": "string",
                        "enum": ["immediate", "next_bar", "fill_1bar", "morph_4bars"],
                        "default": "next_bar"
                    },
                    "apply_bpm": { "type": "boolean", "default": false },
                    "sync_hardware": { "type": "boolean", "default": false }
                },
                "required": ["name"]
            }
        },
        {
            "name": "song_mode",
            "description": "Start or stop a saved multi-pattern Song Chain.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["play", "stop"] },
                    "name": { "type": "string", "description": "Song name (required when action='play')" }
                },
                "required": ["action"]
            }
        }
    ])
}

/// Run MCP JSON-RPC 2.0 over stdin/stdout (for local desktop MCP clients).
pub async fn run_stdio_loop(
    seq: SequencerHandle,
    patterns: Arc<Mutex<PatternStore>>,
) -> Result<(), String> {
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();

    while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let err_resp = JsonRpcResponse::err(None, -32700, format!("parse error: {e}"));
                let out = serde_json::to_string(&err_resp).unwrap() + "\n";
                stdout.write_all(out.as_bytes()).await.map_err(|e| e.to_string())?;
                stdout.flush().await.map_err(|e| e.to_string())?;
                continue;
            }
        };
        if let Some(resp) = handle_rpc(&seq, &patterns, req) {
            let out = serde_json::to_string(&resp).unwrap() + "\n";
            stdout.write_all(out.as_bytes()).await.map_err(|e| e.to_string())?;
            stdout.flush().await.map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drumbrute::{DrumMap, SavedPattern, Song, SongStep};
    use crate::midi::DryRunMidiSink;
    use std::sync::Arc;

    #[test]
    fn mcp_tools_list_and_queue_pattern_roundtrip() {
        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(126.0, DrumMap::default(), sink, false);
        let patterns = Arc::new(Mutex::new(PatternStore::in_memory()));

        let list_req = JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(1)),
            method: "tools/list".into(),
            params: json!({}),
        };
        let list_resp = handle_rpc(&seq, &patterns, list_req).unwrap();
        let tools = list_resp.result.unwrap()["tools"].as_array().unwrap().len();
        assert_eq!(tools, 7);

        let call_req = JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(2)),
            method: "tools/call".into(),
            params: json!({
                "name": "queue_pattern",
                "arguments": {
                    "name": "berlin_dub",
                    "transition": "fill_1bar",
                    "swing": 62,
                    "time_division": "eighth_triplet",
                    "polyrhythm": true,
                    "voice_lengths": { "hat_closed": 7 },
                    "voices": {
                        "kick1": "X...X...X...X...",
                        "hat_closed": "x.o.x.o.x.o.x.o."
                    }
                }
            }),
        };
        let call_resp = handle_rpc(&seq, &patterns, call_req).unwrap();
        assert_eq!(call_resp.result.unwrap()["isError"], false);
        let snap = seq.snapshot();
        assert_eq!(snap.pattern_name, "berlin_dub");
        assert_eq!(snap.swing, 62);
        assert_eq!(snap.time_division, TimeDivision::EighthTriplet);
        assert!(snap.polyrhythm);
        assert_eq!(snap.voice_lengths.get("hat_closed"), Some(&7));

        let solo_req = JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(3)),
            method: "tools/call".into(),
            params: json!({
                "name": "mute_voices",
                "arguments": { "solo": ["kick1"] }
            }),
        };
        assert_eq!(
            handle_rpc(&seq, &patterns, solo_req).unwrap().result.unwrap()["isError"],
            false
        );
        assert_eq!(seq.snapshot().soloed_voices, vec!["kick1".to_string()]);
    }

    #[test]
    fn mcp_library_preset_and_song_recall_work() {
        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(120.0, DrumMap::default(), sink, false);
        let patterns = Arc::new(Mutex::new(PatternStore::in_memory()));

        {
            let mut store = patterns.lock().unwrap();
            let mut voices = BTreeMap::new();
            voices.insert("kick1".to_string(), "X...X...X...X...".to_string());
            store.upsert(SavedPattern {
                name: "club_four".to_string(),
                steps: 16,
                voices,
                bpm: Some(134.0),
                bank: Some(0),
                slot: Some(1),
                swing: 50,
                randomness: 0,
                time_division: TimeDivision::Sixteenth,
                polyrhythm: false,
                voice_lengths: BTreeMap::new(),
                voice_swing: BTreeMap::new(),
                voice_randomness: BTreeMap::new(),
                patch_sheet: BTreeMap::new(),
            }).unwrap();
            store.upsert_song(Song {
                name: "opener".to_string(),
                loop_song: true,
                steps: vec![SongStep {
                    pattern: "club_four".to_string(),
                    bars: 2,
                }],
            }).unwrap();
        }

        let lib_resp = handle_rpc(
            &seq,
            &patterns,
            JsonRpcRequest {
                jsonrpc: Some("2.0".into()),
                id: Some(json!(10)),
                method: "tools/call".into(),
                params: json!({ "name": "list_library", "arguments": {} }),
            },
        )
        .unwrap();
        assert_eq!(lib_resp.result.as_ref().unwrap()["isError"], false);

        let load_resp = handle_rpc(
            &seq,
            &patterns,
            JsonRpcRequest {
                jsonrpc: Some("2.0".into()),
                id: Some(json!(11)),
                method: "tools/call".into(),
                params: json!({
                    "name": "load_preset",
                    "arguments": {
                        "name": "club_four",
                        "transition": "immediate",
                        "apply_bpm": true
                    }
                }),
            },
        )
        .unwrap();
        assert_eq!(load_resp.result.unwrap()["isError"], false);
        assert_eq!(seq.snapshot().pattern_name, "club_four");
        assert!((seq.snapshot().bpm - 134.0).abs() < 0.01);

        let song_play = handle_rpc(
            &seq,
            &patterns,
            JsonRpcRequest {
                jsonrpc: Some("2.0".into()),
                id: Some(json!(12)),
                method: "tools/call".into(),
                params: json!({
                    "name": "song_mode",
                    "arguments": { "action": "play", "name": "opener" }
                }),
            },
        )
        .unwrap();
        assert_eq!(song_play.result.unwrap()["isError"], false);
        assert!(seq.snapshot().active_song.is_some());

        let song_stop = handle_rpc(
            &seq,
            &patterns,
            JsonRpcRequest {
                jsonrpc: Some("2.0".into()),
                id: Some(json!(13)),
                method: "tools/call".into(),
                params: json!({
                    "name": "song_mode",
                    "arguments": { "action": "stop" }
                }),
            },
        )
        .unwrap();
        assert_eq!(song_stop.result.unwrap()["isError"], false);
        assert!(seq.snapshot().active_song.is_none());
    }
}
