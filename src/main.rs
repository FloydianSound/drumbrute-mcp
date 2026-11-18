mod drumbrute;
mod mcp;
mod midi;
mod sequencer;
mod web;

use clap::Parser;
use drumbrute::DrumMap;
use midi::{DryRunMidiSink, MidiSink, MidirSink};
use sequencer::SequencerHandle;
use std::path::PathBuf;
use std::sync::Arc;
use web::{AppState, build_router};

#[derive(Parser, Debug)]
#[command(
    name = "drumbrute-mcp",
    version,
    about = "Real-time Arturia DrumBrute sequencer, MCP server, and DJ web controller"
)]
struct Cli {
    /// List available MIDI output ports and exit
    #[arg(long)]
    list_ports: bool,

    /// Substring of the MIDI output port to connect to (default: auto-match 'DrumBrute')
    #[arg(long, env = "DRUMBRUTE_MIDI_PORT")]
    midi_port: Option<String>,

    /// Run without hardware MIDI (logs notes in dry-run mode for testing)
    #[arg(long)]
    dry_run: bool,

    /// Initial tempo in BPM (40.0 - 240.0)
    #[arg(long, default_value_t = 128.0)]
    bpm: f64,

    /// Start playing immediately on launch
    #[arg(long)]
    autostart: bool,

    /// HTTP listen address for Phone Web UI and Streamable HTTP MCP (/mcp)
    #[arg(long, default_value = "0.0.0.0:8765", env = "DRUMBRUTE_LISTEN")]
    listen: String,

    /// OpenAI-compatible / Ollama chat completions URL for the Phone Web UI prompt box
    #[arg(
        long,
        default_value = "http://127.0.0.1:11434/v1/chat/completions",
        env = "DRUMBRUTE_LLM_URL"
    )]
    llm_url: String,

    /// Model name passed to the local LLM endpoint
    #[arg(long, default_value = "gemma4:e4b", env = "DRUMBRUTE_LLM_MODEL")]
    llm_model: String,

    /// Optional JSON file overriding DrumBrute MIDI channel/note numbers
    #[arg(long)]
    drum_map: Option<PathBuf>,

    /// Run MCP JSON-RPC 2.0 over stdin/stdout (for local desktop MCP clients)
    #[arg(long)]
    mcp_stdio: bool,

    /// Also send MIDI Clock (0xF8) and Start/Stop (note: this starts the DrumBrute's internal sequencer too)
    #[arg(long)]
    send_clock: bool,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    if cli.list_ports {
        match MidirSink::list_ports() {
            Ok(ports) if ports.is_empty() => println!("No MIDI output ports found."),
            Ok(ports) => {
                println!("Available MIDI output ports:");
                for (i, p) in ports.iter().enumerate() {
                    println!("  [{i}] {p}");
                }
            }
            Err(e) => eprintln!("Error listing MIDI ports: {e}"),
        }
        return Ok(());
    }

    let drum_map = if let Some(path) = &cli.drum_map {
        let raw = std::fs::read_to_string(path)?;
        serde_json::from_str::<DrumMap>(&raw)?
    } else {
        DrumMap::default()
    };

    let sink: Arc<dyn MidiSink> = if cli.dry_run {
        Arc::new(DryRunMidiSink::new(!cli.mcp_stdio))
    } else {
        Arc::new(MidirSink::connect(cli.midi_port.as_deref())?)
    };

    let seq = SequencerHandle::new(cli.bpm, drum_map, sink, cli.send_clock);
    let _seq_thread = seq.spawn_loop();

    if cli.autostart {
        seq.play();
    }

    if cli.mcp_stdio {
        mcp::run_stdio_loop(seq).await?;
        return Ok(());
    }

    let app_state = AppState {
        seq: seq.clone(),
        llm_url: cli.llm_url.clone(),
        llm_model: cli.llm_model.clone(),
        http_client: reqwest::Client::new(),
    };

    let router = build_router(app_state);
    let listener = tokio::net::TcpListener::bind(&cli.listen).await?;
    eprintln!("drumbrute-mcp listening on http://{}", cli.listen);
    eprintln!("  Phone/DJ Web UI : http://{}/", cli.listen);
    eprintln!("  HTTP MCP endpoint: http://{}/mcp", cli.listen);
    eprintln!("  MIDI port        : {}", seq.snapshot().midi_port);
    eprintln!("  LLM endpoint     : {} ({})", cli.llm_url, cli.llm_model);

    axum::serve(listener, router).await?;
    Ok(())
}
