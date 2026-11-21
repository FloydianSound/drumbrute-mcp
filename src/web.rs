use crate::drumbrute::{
    Pattern, PatternMode, PatternStore, SavedPattern, Song, TimeDivision, TransitionMode, VOICES,
};
use crate::mcp::{JsonRpcRequest, handle_rpc};
use crate::sequencer::{ClockSource, SequencerHandle};
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Json};
use axum::routing::{delete, get, post};
use axum::Router;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub struct AppState {
    pub seq: SequencerHandle,
    pub patterns: Arc<Mutex<PatternStore>>,
    pub llm_url: String,
    pub llm_model: String,
    pub http_client: reqwest::Client,
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(index_html))
        .route("/ui/style.css", get(ui_css))
        .route("/ui/synth.js", get(ui_synth_js))
        .route("/ui/app.js", get(ui_js))
        .route("/mcp", post(mcp_http))
        .route("/api/state", get(api_state))
        .route("/api/events", get(api_events))
        .route("/api/patterns", get(api_patterns_list).post(api_patterns_save))
        .route("/api/patterns/{name}", delete(api_patterns_delete))
        .route("/api/patterns/{name}/load", post(api_patterns_load))
        .route("/api/songs", get(api_songs_list).post(api_songs_save))
        .route("/api/songs/{name}", delete(api_songs_delete))
        .route("/api/songs/{name}/play", post(api_songs_play))
        .route("/api/library/export", get(api_library_export))
        .route("/api/library/import", post(api_library_import))
        .route("/api/hardware", get(api_hardware_get))
        .route("/api/hardware/sync", post(api_hardware_sync))
        .route("/api/hardware/param", post(api_hardware_param))
        .route("/api/hardware/program", post(api_hardware_program))
        .route("/api/control", post(api_control))
        .route("/api/prompt", post(api_prompt))
        .with_state(state)
}

async fn index_html() -> Html<&'static str> {
    Html(include_str!("ui/index.html"))
}

async fn ui_css() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("ui/style.css"),
    )
}

async fn ui_synth_js() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/javascript; charset=utf-8")],
        include_str!("ui/synth.js"),
    )
}

async fn ui_js() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/javascript; charset=utf-8")],
        include_str!("ui/app.js"),
    )
}

async fn mcp_http(
    State(app): State<AppState>,
    Json(req): Json<JsonRpcRequest>,
) -> impl IntoResponse {
    match handle_rpc(&app.seq, &app.patterns, req) {
        Some(resp) => (StatusCode::OK, Json(serde_json::to_value(resp).unwrap())),
        None => (StatusCode::NO_CONTENT, Json(json!({}))),
    }
}

async fn api_state(State(app): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(app.seq.snapshot()).unwrap())
}

async fn api_events(
    State(app): State<AppState>,
) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let rx = app.seq.subscribe_state();
    let stream = futures_util::stream::unfold(
        (app.seq.clone(), rx, false, false),
        |(seq, mut rx, sent_initial, flash_clear_pending)| async move {
            if !sent_initial {
                let snap = seq.snapshot();
                let pending = !snap.playing && !snap.active_voices.is_empty();
                let data = serde_json::to_string(&snap).unwrap_or_default();
                return Some((Ok(Event::default().data(data)), (seq, rx, true, pending)));
            }

            if flash_clear_pending {
                tokio::select! {
                    res = rx.changed() => {
                        if res.is_err() {
                            return None;
                        }
                    }
                    _ = tokio::time::sleep(Duration::from_millis(130)) => {}
                }
            } else if rx.changed().await.is_err() {
                return None;
            }

            let snap = seq.snapshot();
            let pending = !snap.playing && !snap.active_voices.is_empty();
            let data = serde_json::to_string(&snap).unwrap_or_default();
            Some((Ok(Event::default().data(data)), (seq, rx, true, pending)))
        },
    );
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

async fn api_patterns_list(State(app): State<AppState>) -> Json<Value> {
    let list = app.patterns.lock().unwrap().list();
    Json(json!({ "patterns": list }))
}

#[derive(Deserialize)]
struct SavePatternReq {
    name: String,
    include_bpm: Option<bool>,
    bank: Option<u8>,
    slot: Option<u8>,
    patch_sheet: Option<BTreeMap<String, f32>>,
}

async fn api_patterns_save(
    State(app): State<AppState>,
    Json(req): Json<SavePatternReq>,
) -> impl IntoResponse {
    let (pat, bpm) = {
        let mut st = app.seq.state.lock().unwrap();
        if let Some(ps) = req.patch_sheet.clone() {
            st.current.patch_sheet = ps;
        }
        (st.current.clone(), st.bpm)
    };
    let include_bpm = req.include_bpm.unwrap_or(true);
    let mut entry = SavedPattern::from_pattern(req.name, &pat, include_bpm.then_some(bpm));
    entry.bank = req.bank;
    entry.slot = req.slot;
    let (saved, list) = {
        let mut store = app.patterns.lock().unwrap();
        match store.save(entry) {
            Ok(saved) => (saved, store.list()),
            Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
        }
    };
    {
        let mut st = app.seq.state.lock().unwrap();
        st.current.name = saved.name.clone();
        st.push_midi_log("UI", format!("Saved pattern '{}'", saved.name));
    }
    app.seq.notify_state();
    (
        StatusCode::OK,
        Json(json!({ "saved": saved, "patterns": list })),
    )
}

#[derive(Deserialize, Default)]
struct LoadPatternReq {
    transition: Option<TransitionMode>,
    apply_bpm: Option<bool>,
    sync_hardware: Option<bool>,
}

async fn api_patterns_load(
    State(app): State<AppState>,
    Path(name): Path<String>,
    Json(req): Json<LoadPatternReq>,
) -> impl IntoResponse {
    let saved = app.patterns.lock().unwrap().get(&name).cloned();
    let Some(saved) = saved else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("pattern '{name}' not found") })),
        );
    };
    let pattern = match saved.to_pattern() {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error": e })),
            );
        }
    };
    if req.apply_bpm == Some(true)
        && let Some(bpm) = saved.bpm
    {
        app.seq.set_bpm(bpm);
    }
    if req.sync_hardware == Some(true)
        && let (Some(bank), Some(slot)) = (saved.bank, saved.slot)
    {
        let _ = app.seq.send_hardware_program(bank, slot);
    }
    let transition = req.transition.unwrap_or(TransitionMode::NextBar);
    {
        let mut st = app.seq.state.lock().unwrap();
        st.queue_pattern(pattern, PatternMode::Replace, transition);
        st.push_midi_log("UI", format!("Load '{}' ({transition:?})", saved.name));
    }
    app.seq.notify_state();
    (
        StatusCode::OK,
        Json(serde_json::to_value(app.seq.snapshot()).unwrap()),
    )
}

async fn api_patterns_delete(
    State(app): State<AppState>,
    Path(name): Path<String>,
) -> impl IntoResponse {
    let (deleted, list) = {
        let mut store = app.patterns.lock().unwrap();
        match store.delete(&name) {
            Ok(d) => (d, store.list()),
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": e })),
                );
            }
        }
    };
    if !deleted {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("pattern '{name}' not found") })),
        );
    }
    app.seq
        .state
        .lock()
        .unwrap()
        .push_midi_log("UI", format!("Deleted pattern '{name}'"));
    app.seq.notify_state();
    (
        StatusCode::OK,
        Json(json!({ "deleted": name, "patterns": list })),
    )
}

async fn api_songs_list(State(app): State<AppState>) -> Json<Value> {
    let songs = app.patterns.lock().unwrap().list_songs();
    Json(json!({ "songs": songs }))
}

async fn api_songs_save(
    State(app): State<AppState>,
    Json(req): Json<Song>,
) -> impl IntoResponse {
    let (saved, songs) = {
        let mut store = app.patterns.lock().unwrap();
        match store.save_song(req) {
            Ok(saved) => (saved, store.list_songs()),
            Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
        }
    };
    app.seq
        .state
        .lock()
        .unwrap()
        .push_midi_log("UI", format!("Saved song '{}'", saved.name));
    app.seq.notify_state();
    (StatusCode::OK, Json(json!({ "saved": saved, "songs": songs })))
}

async fn api_songs_delete(
    State(app): State<AppState>,
    Path(name): Path<String>,
) -> impl IntoResponse {
    let (deleted, songs) = {
        let mut store = app.patterns.lock().unwrap();
        match store.delete_song(&name) {
            Ok(d) => (d, store.list_songs()),
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": e })),
                );
            }
        }
    };
    if !deleted {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("song '{name}' not found") })),
        );
    }
    app.seq
        .state
        .lock()
        .unwrap()
        .push_midi_log("UI", format!("Deleted song '{name}'"));
    app.seq.notify_state();
    (
        StatusCode::OK,
        Json(json!({ "deleted": name, "songs": songs })),
    )
}

async fn api_songs_play(
    State(app): State<AppState>,
    Path(name): Path<String>,
) -> impl IntoResponse {
    let res = {
        let store = app.patterns.lock().unwrap();
        let Some(song) = store.get_song(&name).cloned() else {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": format!("song '{name}' not found") })),
            );
        };
        app.seq.start_song(&song, &store)
    };
    match res {
        Ok(()) => (
            StatusCode::OK,
            Json(serde_json::to_value(app.seq.snapshot()).unwrap()),
        ),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct ImportLibraryReq {
    #[serde(default)]
    patterns: BTreeMap<String, SavedPattern>,
    #[serde(default)]
    songs: BTreeMap<String, Song>,
    replace: Option<bool>,
}

async fn api_library_export(State(app): State<AppState>) -> impl IntoResponse {
    let raw = match app.patterns.lock().unwrap().export_json() {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
                json!({ "error": e }).to_string(),
            )
                .into_response();
        }
    };
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"drumbrute-patterns.json\"",
            ),
        ],
        raw,
    )
    .into_response()
}

async fn api_library_import(
    State(app): State<AppState>,
    Json(req): Json<ImportLibraryReq>,
) -> impl IntoResponse {
    let replace = req.replace.unwrap_or(false);
    let mut store = app.patterns.lock().unwrap();
    match store.import_library(req.patterns, req.songs, replace) {
        Ok((imported_patterns, imported_songs)) => (
            StatusCode::OK,
            Json(json!({
                "imported_patterns": imported_patterns,
                "imported_songs": imported_songs,
                "patterns": store.list(),
                "songs": store.list_songs(),
            })),
        ),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

async fn api_hardware_get(State(app): State<AppState>) -> Json<Value> {
    let hw = app.seq.hardware_config();
    let synced_count = hw.values.len();
    Json(json!({
        "firmware": hw.firmware,
        "values": hw.values,
        "synced_count": synced_count,
        "specs": crate::sysex::specs_dto()
    }))
}

async fn api_hardware_sync(State(app): State<AppState>) -> Json<Value> {
    app.seq.sync_hardware_settings();
    Json(json!({
        "status": "syncing",
        "count": crate::sysex::ALL_PARAMS.len()
    }))
}

#[derive(Deserialize)]
struct HardwareParamReq {
    param: u8,
    value: u8,
}

async fn api_hardware_param(
    State(app): State<AppState>,
    Json(req): Json<HardwareParamReq>,
) -> impl IntoResponse {
    match app.seq.send_arturia_param(req.param, req.value) {
        Ok(label) => {
            let hw = app.seq.hardware_config();
            let synced_count = hw.values.len();
            (
                StatusCode::OK,
                Json(json!({
                    "label": label,
                    "firmware": hw.firmware,
                    "values": hw.values,
                    "synced_count": synced_count
                })),
            )
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))),
    }
}

#[derive(Deserialize)]
struct HardwareProgramReq {
    bank: Option<u8>,
    pattern: Option<u8>,
    song: Option<u8>,
}

async fn api_hardware_program(
    State(app): State<AppState>,
    Json(req): Json<HardwareProgramReq>,
) -> impl IntoResponse {
    if let Some(song) = req.song {
        if let Err(e) = app.seq.send_hardware_song(song) {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": e })));
        }
    } else if let (Some(bank), Some(pattern)) = (req.bank, req.pattern) {
        if let Err(e) = app.seq.send_hardware_program(bank, pattern) {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": e })));
        }
    } else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "provide either 'song' (0..=15) or 'bank' (0..=3) + 'pattern' (0..=15)" })),
        );
    }
    (
        StatusCode::OK,
        Json(serde_json::to_value(app.seq.snapshot()).unwrap()),
    )
}

#[derive(Deserialize)]
struct ControlReq {
    action: String,
    delta_ms: Option<i64>,
    delta: Option<f64>,
    bpm: Option<f64>,
    clear: Option<bool>,
    voice: Option<String>,
    clock_source: Option<ClockSource>,
    time_division: Option<TimeDivision>,
    value: Option<u8>,
    swing: Option<u8>,
    randomness: Option<u8>,
    velocity: Option<u8>,
    step: Option<usize>,
    steps: Option<usize>,
    last_step: Option<usize>,
    length: Option<usize>,
    from_bar: Option<usize>,
    to_bar: Option<usize>,
    param: Option<u8>,
    patch_sheet: Option<BTreeMap<String, f32>>,
}

async fn api_control(
    State(app): State<AppState>,
    Json(req): Json<ControlReq>,
) -> impl IntoResponse {
    match req.action.as_str() {
        "play" => app.seq.play(),
        "pause" => app.seq.pause(),
        "stop" => app.seq.stop(),
        "tap_tempo" => {
            app.seq.tap_tempo();
        }
        "toggle_rec" => {
            app.seq.toggle_recording();
        }
        "set_clock_source" => {
            let Some(src) = req.clock_source else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "missing 'clock_source'" })),
                );
            };
            if let Err(e) = app.seq.set_clock_source(src) {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": e })));
            }
        }
        "set_swing" => {
            if req.clear == Some(true)
                && let Some(v) = req.voice.as_deref()
            {
                app.seq.clear_voice_swing(v);
            } else {
                let val = req.swing.or(req.value).unwrap_or(50);
                app.seq.set_swing(val, req.voice.as_deref());
            }
        }
        "set_randomness" => {
            if req.clear == Some(true)
                && let Some(v) = req.voice.as_deref()
            {
                app.seq.clear_voice_randomness(v);
            } else {
                let val = req.randomness.or(req.value).unwrap_or(0);
                app.seq.set_randomness(val, req.voice.as_deref());
            }
        }
        "set_time_division" => {
            let Some(div) = req.time_division else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "missing 'time_division'" })),
                );
            };
            app.seq.set_time_division(div);
        }
        "toggle_polyrhythm" => {
            app.seq.toggle_polyrhythm();
        }
        "set_voice_last_step" => {
            let Some(voice) = req.voice else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "missing 'voice'" })),
                );
            };
            let len = req
                .last_step
                .or(req.steps)
                .or_else(|| req.value.map(usize::from))
                .unwrap_or(0);
            if let Err(e) = app.seq.set_voice_last_step(&voice, len) {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": e })));
            }
        }
        "set_step_repeat" => {
            let len = req.length.or(req.steps).or_else(|| req.value.map(usize::from));
            if let Err(e) = app.seq.set_step_repeat(len) {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": e })));
            }
        }
        "set_roller" => app.seq.set_roller_cc(req.value.unwrap_or(0)),
        "toggle_roller_tx_hw" => {
            app.seq.toggle_roller_tx_hw();
        }
        "trigger_voice" => {
            if let Some(v) = req.voice {
                app.seq.trigger_voice(&v, req.velocity.unwrap_or(110));
            }
        }
        "toggle_step" => {
            if let (Some(v), Some(step)) = (req.voice, req.step) {
                app.seq.toggle_step(&v, step);
            }
        }
        "cycle_step" => {
            if let (Some(v), Some(step)) = (req.voice, req.step) {
                app.seq.cycle_step(&v, step);
            }
        }
        "set_step_velocity" => {
            let (Some(v), Some(step)) = (req.voice, req.step) else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "missing 'voice' or 'step'" })),
                );
            };
            let vel = req.velocity.or(req.value).unwrap_or(0);
            app.seq.set_step_velocity(&v, step, vel);
        }
        "clear_pattern" => app.seq.clear_pattern(),
        "clear_voice" => {
            if let Some(v) = req.voice {
                app.seq.clear_voice(&v);
            }
        }
        "copy_bar" => {
            let from_bar = req.from_bar.unwrap_or(0);
            let to_bar = req.to_bar.unwrap_or(1);
            if let Err(e) = app.seq.copy_bar(from_bar, to_bar) {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": e })));
            }
        }
        "toggle_accent_paint" => {
            app.seq.toggle_accent_paint();
        }
        "stop_song" => app.seq.stop_song(),
        "set_patch_sheet" => {
            let Some(ps) = req.patch_sheet else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "missing 'patch_sheet'" })),
                );
            };
            app.seq.set_patch_sheet(ps);
        }
        "set_steps" => {
            let steps = req.steps.unwrap_or(16);
            if let Err(e) = app.seq.set_steps(steps) {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": e })));
            }
        }
        "sysex_param" => {
            let (Some(param), Some(value)) = (req.param, req.value) else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "missing 'param' or 'value'" })),
                );
            };
            if let Err(e) = app.seq.send_arturia_param(param, value) {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": e })));
            }
        }
        "revert" => {
            {
                let mut st = app.seq.state.lock().unwrap();
                if let Err(e) = st.revert_pattern() {
                    return (StatusCode::BAD_REQUEST, Json(json!({ "error": e })));
                }
            }
            app.seq.notify_state();
        }
        "nudge_ms" => app.seq.nudge_ms(req.delta_ms.unwrap_or(0)),
        "set_bpm" => {
            let Some(bpm) = req.bpm else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "missing 'bpm'" })),
                );
            };
            app.seq.set_bpm(bpm);
        }
        "bpm_delta" => {
            let cur = app.seq.snapshot().bpm;
            app.seq.set_bpm(cur + req.delta.unwrap_or(0.0));
        }
        "toggle_mute" => {
            if let Some(v) = req.voice {
                {
                    let mut st = app.seq.state.lock().unwrap();
                    if !st.muted.remove(&v) {
                        st.muted.insert(v);
                    }
                }
                app.seq.notify_state();
            }
        }
        "toggle_solo" => {
            if let Some(v) = req.voice {
                app.seq.toggle_solo(&v);
            }
        }
        "clear_solo" => app.seq.clear_solo(),
        "clear_mute_solo" => app.seq.clear_mute_solo(),
        "unmute_all" => {
            app.seq.state.lock().unwrap().muted.clear();
            app.seq.notify_state();
        }
        other => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("unknown action: {other}") })),
            );
        }
    }
    (StatusCode::OK, Json(serde_json::to_value(app.seq.snapshot()).unwrap()))
}

#[derive(Deserialize)]
struct PromptReq {
    prompt: String,
    transition: Option<TransitionMode>,
}

#[derive(Deserialize)]
struct LlmPatternReply {
    name: Option<String>,
    bpm: Option<f64>,
    steps: Option<usize>,
    voices: BTreeMap<String, String>,
}

async fn api_prompt(
    State(app): State<AppState>,
    Json(req): Json<PromptReq>,
) -> impl IntoResponse {
    let snap = app.seq.snapshot();
    let voice_list: Vec<&str> = VOICES.iter().map(|&(n, _)| n).collect();

    let system_prompt = format!(
        "You are a live DrumBrute drum machine programmer for a DJ. \
         Output ONLY valid JSON (no markdown, no explanation) with fields: \
         {{\"name\": string, \"bpm\": number|null, \"steps\": 16|32, \"voices\": {{voice: step_string}}}}. \
         Available voices: {:?}. \
         Include ONLY active voices that have hits (omit silent voices). \
         Step chars: X=accent, x=normal, o=ghost, .=rest. Keep strings exact length 16 or 32 \
         (e.g. \"kick1\": \"X...X...X...X...\").",
        voice_list
    );

    let user_msg = format!(
        "Current BPM: {:.1}\nCurrent pattern ({}): {}\n\nDJ request: {}",
        snap.bpm,
        snap.pattern_name,
        serde_json::to_string(&snap.pattern_notation).unwrap_or_default(),
        req.prompt
    );

    let payload = json!({
        "model": app.llm_model,
        "temperature": 0.6,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_msg }
        ]
    });

    let resp = match app.http_client.post(&app.llm_url).json(&payload).send().await {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("LLM request failed ({}): {e}", app.llm_url) })),
            );
        }
    };

    let status = resp.status();
    let body: Value = match resp.json().await {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("invalid LLM JSON response ({status}): {e}") })),
            );
        }
    };

    if !status.is_success() {
        let msg = body["error"]["message"]
            .as_str()
            .or_else(|| body["error"].as_str())
            .map(str::to_string)
            .unwrap_or_else(|| body.to_string());
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("LLM error ({status}): {msg}") })),
        );
    }

    let raw_content = body["choices"][0]["message"]["content"]
        .as_str()
        .or_else(|| body["message"]["content"].as_str())
        .unwrap_or_default();

    let stripped = strip_think_blocks(raw_content);
    let json_slice = extract_json_object(&stripped);
    if json_slice.is_empty() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "error": format!("empty LLM content; raw response: {body}") })),
        );
    }
    let parsed: LlmPatternReply = match serde_json::from_str(json_slice) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({
                    "error": format!("could not parse LLM pattern JSON: {e}"),
                    "raw": raw_content
                })),
            );
        }
    };

    let pat_name = parsed.name.unwrap_or_else(|| "dj_prompt".into());
    let mut normalized_voices = BTreeMap::new();
    for (raw_voice, notation) in parsed.voices {
        if let Some(canon) = normalize_llm_voice(&raw_voice) {
            normalized_voices.insert(canon.to_string(), notation);
        }
    }
    if normalized_voices.is_empty() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "error": "LLM response did not contain any recognized DrumBrute voices",
                "raw": raw_content
            })),
        );
    }
    let snapped_steps = parsed.steps.map(|s| match s {
        0..=16 => 16,
        17..=32 => 32,
        33..=48 => 48,
        _ => 64,
    });
    let pattern = match Pattern::from_notation(&pat_name, &normalized_voices, snapped_steps) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error": e })),
            );
        }
    };
    if pattern.tracks.is_empty() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "error": "LLM generated an empty pattern with no active hits",
                "raw": raw_content
            })),
        );
    }

    if let Some(bpm) = parsed.bpm {
        app.seq.set_bpm(bpm);
    }
    let transition = req.transition.unwrap_or(TransitionMode::Fill1Bar);
    {
        let mut st = app.seq.state.lock().unwrap();
        st.queue_pattern(pattern, PatternMode::Replace, transition);
        st.push_midi_log("UI", format!("AI Prompt -> '{pat_name}' ({transition:?})"));
    }
    app.seq.notify_state();

    (
        StatusCode::OK,
        Json(json!({
            "pattern": pat_name,
            "transition": transition,
            "state": app.seq.snapshot()
        })),
    )
}

fn normalize_llm_voice(raw: &str) -> Option<&'static str> {
    let key = raw.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    if let Some(&(canon, _)) = VOICES.iter().find(|&&(v, _)| v == key) {
        return Some(canon);
    }
    match key.as_str() {
        "kick" | "bd" | "kick_1" => Some("kick1"),
        "kick_2" => Some("kick2"),
        "sd" => Some("snare"),
        "cp" => Some("clap"),
        "rimshot" => Some("rim"),
        "clave" => Some("claves"),
        "ch" | "hihat" | "hi_hat" | "closed_hat" | "closed_hihat" => Some("hat_closed"),
        "oh" | "open_hat" | "open_hihat" => Some("hat_open"),
        "hi_conga" | "high_conga" => Some("conga_high"),
        "hi_tom" | "high_tom" => Some("tom_high"),
        "lo_conga" | "low_conga" => Some("conga_low"),
        "lo_tom" | "low_tom" => Some("tom_low"),
        "crash" | "ride" => Some("cymbal"),
        "reverse_cymbal" => Some("rev_cymbal"),
        "maraca" | "shaker" => Some("maracas"),
        "tamb" => Some("tambourine"),
        "fm_drum" | "laser" => Some("zap"),
        _ => None,
    }
}

fn strip_think_blocks(s: &str) -> String {
    let mut out = s.to_string();
    while let (Some(start), Some(end)) = (out.find("<think>"), out.find("</think>")) {
        if end > start {
            out.replace_range(start..end + "</think>".len(), "");
        } else {
            break;
        }
    }
    out
}

fn extract_json_object(s: &str) -> &str {
    if let (Some(start), Some(end)) = (s.find('{'), s.rfind('}'))
        && end >= start
    {
        return &s[start..=end];
    }
    s.trim()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drumbrute::DrumMap;
    use crate::midi::DryRunMidiSink;

    #[tokio::test]
    async fn serves_split_ui_assets_and_api_state() {
        let uniq = format!(
            "drumbrute_web_test_{}_{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(uniq);
        let _ = std::fs::remove_file(&path);

        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(128.0, DrumMap::default(), sink, false);
        let patterns = Arc::new(Mutex::new(PatternStore::load(path.clone()).unwrap()));
        let state = AppState {
            seq,
            patterns,
            llm_url: "http://127.0.0.1:11434/v1/chat/completions".into(),
            llm_model: "gemma4:e4b".into(),
            http_client: reqwest::Client::new(),
        };

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, build_router(state)).await;
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base = format!("http://{addr}");

        let html_resp = client.get(format!("{base}/")).send().await.unwrap();
        assert_eq!(html_resp.status(), StatusCode::OK);
        let html = html_resp.text().await.unwrap();
        assert!(html.contains(r#"id="chassisView""#));
        assert!(html.contains(r#"id="compactView""#));
        assert!(html.contains("PATCH SHEET"));
        assert!(html.contains("<svg"));
        assert!(html.contains("/ui/synth.js"));
        assert!(html.contains(r#"id="localAudioBtn""#));
        assert!(html.contains(r#"id="cLocalAudioBtn""#));

        let css_resp = client.get(format!("{base}/ui/style.css")).send().await.unwrap();
        assert_eq!(css_resp.status(), StatusCode::OK);
        let css_ct = css_resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string();
        assert!(css_ct.contains("text/css"), "ct={css_ct}");
        let css = css_resp.text().await.unwrap();
        assert!(css.contains(".wood-cheek-l"));

        let synth_resp = client.get(format!("{base}/ui/synth.js")).send().await.unwrap();
        assert_eq!(synth_resp.status(), StatusCode::OK);
        let synth_ct = synth_resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string();
        assert!(synth_ct.contains("application/javascript"), "ct={synth_ct}");
        let synth_js = synth_resp.text().await.unwrap();
        assert!(synth_js.contains("DrumBruteSynth"));

        let js_resp = client.get(format!("{base}/ui/app.js")).send().await.unwrap();
        assert_eq!(js_resp.status(), StatusCode::OK);
        let js_ct = js_resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string();
        assert!(js_ct.contains("application/javascript"), "ct={js_ct}");
        let js = js_resp.text().await.unwrap();
        assert!(js.contains("setPointerCapture"));

        let state_resp = client.get(format!("{base}/api/state")).send().await.unwrap();
        assert_eq!(state_resp.status(), StatusCode::OK);
        let state_json: Value = state_resp.json().await.unwrap();
        assert_eq!(state_json["bpm"], 128.0);
        assert_eq!(state_json["pattern_steps"], 16);
        assert!(state_json["hit_seq"].is_u64());
        assert!(state_json["recent_hits"].is_array());

        server.abort();
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn api_prompt_normalizes_aliases_and_queues_pattern() {
        let mock_llm = Router::new().route(
            "/v1/chat/completions",
            post(|| async {
                let content = concat!(
                    "<think>planning beat...</think>\n```json\n",
                    r#"{"name":"alias_techno","bpm":134,"steps":24,"voices":{"kick":"X...X...X...X...","hihat":"..x...x...x...x.","fm_drum":"...............X"}}"#,
                    "\n```"
                );
                Json(json!({
                    "choices": [{
                        "message": { "role": "assistant", "content": content }
                    }]
                }))
            }),
        );
        let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        let llm_server = tokio::spawn(async move {
            let _ = axum::serve(llm_listener, mock_llm).await;
        });

        let uniq = format!(
            "drumbrute_prompt_test_{}_{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(uniq);
        let _ = std::fs::remove_file(&path);

        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(128.0, DrumMap::default(), sink, false);
        let patterns = Arc::new(Mutex::new(PatternStore::load(path.clone()).unwrap()));
        let state = AppState {
            seq,
            patterns,
            llm_url: format!("http://{llm_addr}/v1/chat/completions"),
            llm_model: "gemma4:e4b".into(),
            http_client: reqwest::Client::builder().no_proxy().build().unwrap(),
        };

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, build_router(state)).await;
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let resp = client
            .post(format!("http://{addr}/api/prompt"))
            .json(&json!({ "prompt": "driving techno", "transition": "immediate" }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["pattern"], "alias_techno");
        assert_eq!(body["state"]["bpm"], 134.0);
        assert_eq!(body["state"]["pattern_name"], "alias_techno");
        assert_eq!(body["state"]["pattern_steps"], 32);
        assert!(body["state"]["pattern_notation"]["kick1"].is_string());
        assert!(body["state"]["pattern_notation"]["hat_closed"].is_string());
        assert!(body["state"]["pattern_notation"]["zap"].is_string());
        assert!(
            body["state"]["recent_midi"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["summary"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("AI Prompt -> 'alias_techno'"))
        );

        server.abort();
        llm_server.abort();
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn api_library_export_and_import_roundtrip() {
        let uniq = format!(
            "drumbrute_lib_test_{}_{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(uniq);
        let _ = std::fs::remove_file(&path);

        let sink = Arc::new(DryRunMidiSink::new(false));
        let seq = SequencerHandle::new(128.0, DrumMap::default(), sink, false);
        let patterns = Arc::new(Mutex::new(PatternStore::load(path.clone()).unwrap()));
        let state = AppState {
            seq,
            patterns,
            llm_url: "http://127.0.0.1:11434/v1/chat/completions".into(),
            llm_model: "gemma4:e4b".into(),
            http_client: reqwest::Client::builder().no_proxy().build().unwrap(),
        };

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, build_router(state)).await;
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let import_body = json!({
            "replace": true,
            "patterns": {
                "warehouse": {
                    "name": "warehouse",
                    "steps": 16,
                    "voices": { "kick1": "X...X...X...X..." },
                    "bpm": 132.0
                }
            },
            "songs": {
                "warmup": {
                    "name": "warmup",
                    "loop_song": false,
                    "steps": [{ "pattern": "warehouse", "bars": 4 }]
                }
            }
        });
        let imp = client
            .post(format!("http://{addr}/api/library/import"))
            .json(&import_body)
            .send()
            .await
            .unwrap();
        assert_eq!(imp.status(), StatusCode::OK);
        let imp_json: Value = imp.json().await.unwrap();
        assert_eq!(imp_json["imported_patterns"], 1);
        assert_eq!(imp_json["imported_songs"], 1);

        let exp = client
            .get(format!("http://{addr}/api/library/export"))
            .send()
            .await
            .unwrap();
        assert_eq!(exp.status(), StatusCode::OK);
        let exp_json: Value = exp.json().await.unwrap();
        assert_eq!(exp_json["patterns"]["warehouse"]["bpm"], 132.0);
        assert_eq!(exp_json["songs"]["warmup"]["steps"][0]["bars"], 4);

        server.abort();
        let _ = std::fs::remove_file(&path);
    }
}
