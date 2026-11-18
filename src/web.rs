use crate::drumbrute::{Pattern, PatternMode, TransitionMode, VOICES};
use crate::mcp::{JsonRpcRequest, handle_rpc};
use crate::sequencer::{ClockSource, SequencerHandle};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Json};
use axum::routing::{get, post};
use axum::Router;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone)]
pub struct AppState {
    pub seq: SequencerHandle,
    pub llm_url: String,
    pub llm_model: String,
    pub http_client: reqwest::Client,
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(index_html))
        .route("/mcp", post(mcp_http))
        .route("/api/state", get(api_state))
        .route("/api/control", post(api_control))
        .route("/api/prompt", post(api_prompt))
        .with_state(state)
}

async fn index_html() -> Html<&'static str> {
    Html(include_str!("ui.html"))
}

async fn mcp_http(
    State(app): State<AppState>,
    Json(req): Json<JsonRpcRequest>,
) -> impl IntoResponse {
    match handle_rpc(&app.seq, req) {
        Some(resp) => (StatusCode::OK, Json(serde_json::to_value(resp).unwrap())),
        None => (StatusCode::NO_CONTENT, Json(json!({}))),
    }
}

async fn api_state(State(app): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(app.seq.snapshot()).unwrap())
}

#[derive(Deserialize)]
struct ControlReq {
    action: String,
    delta_ms: Option<i64>,
    delta: Option<f64>,
    voice: Option<String>,
    clock_source: Option<ClockSource>,
    value: Option<u8>,
    velocity: Option<u8>,
    step: Option<usize>,
}

async fn api_control(
    State(app): State<AppState>,
    Json(req): Json<ControlReq>,
) -> impl IntoResponse {
    match req.action.as_str() {
        "play" => app.seq.play(),
        "stop" => app.seq.stop(),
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
        "set_roller" => app.seq.set_roller_cc(req.value.unwrap_or(0)),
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
        "revert" => {
            let mut st = app.seq.state.lock().unwrap();
            if let Err(e) = st.revert_pattern() {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": e })));
            }
        }
        "nudge_ms" => app.seq.nudge_ms(req.delta_ms.unwrap_or(0)),
        "bpm_delta" => {
            let cur = app.seq.snapshot().bpm;
            app.seq.set_bpm(cur + req.delta.unwrap_or(0.0));
        }
        "toggle_mute" => {
            if let Some(v) = req.voice {
                let mut st = app.seq.state.lock().unwrap();
                if !st.muted.remove(&v) {
                    st.muted.insert(v);
                }
            }
        }
        "unmute_all" => {
            app.seq.state.lock().unwrap().muted.clear();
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
         Step chars: X=accent, x=normal, o=ghost, .=rest. Keep strings 16 or 32 chars.",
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
    let pattern = match Pattern::from_notation(&pat_name, &parsed.voices, parsed.steps) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error": e })),
            );
        }
    };

    if let Some(bpm) = parsed.bpm {
        app.seq.set_bpm(bpm);
    }
    let transition = req.transition.unwrap_or(TransitionMode::Fill1Bar);
    {
        let mut st = app.seq.state.lock().unwrap();
        st.queue_pattern(pattern, PatternMode::Replace, transition);
    }

    (
        StatusCode::OK,
        Json(json!({
            "pattern": pat_name,
            "transition": transition,
            "state": app.seq.snapshot()
        })),
    )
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
