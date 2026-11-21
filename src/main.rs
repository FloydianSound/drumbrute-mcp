mod drumbrute;
mod link;
mod mcp;
mod midi;
mod osc;
mod sequencer;
mod sysex;
mod web;

use clap::Parser;
use drumbrute::{DrumMap, PatternStore};
use link::LinkBridge;
use midi::{DryRunMidiSink, MidiInputMsg, MidiSink, MidirInput, MidirSink};
use sequencer::{ClockSource, SequencerHandle};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use web::{AppState, build_router};

#[derive(Parser, Debug)]
#[command(
    name = "drumbrute-mcp",
    version,
    about = "Real-time Arturia DrumBrute sequencer, MCP server, and DJ web controller"
)]
struct Cli {
    /// List available MIDI output & input ports and exit
    #[arg(long)]
    list_ports: bool,

    /// Substring of the MIDI output port to connect to (default: auto-match 'DrumBrute')
    #[arg(long, env = "DRUMBRUTE_MIDI_PORT")]
    midi_port: Option<String>,

    /// Substring of the MIDI input port for hardware controls & --clock-source drumbrute (default: --midi-port or 'DrumBrute')
    #[arg(long, env = "DRUMBRUTE_MIDI_IN_PORT")]
    midi_in_port: Option<String>,

    /// Clock master: internal timer, Ableton Link (e.g. Traktor), or DrumBrute hardware MIDI clock
    #[arg(long, value_enum, default_value_t = ClockSource::Internal, env = "DRUMBRUTE_CLOCK_SOURCE")]
    clock_source: ClockSource,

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

    /// Send MIDI Clock (0xF8) and Start/Stop out to DrumBrute (ignored when --clock-source=drumbrute)
    #[arg(long)]
    send_clock: bool,

    /// JSON file for saving and loading Web UI drum patterns
    #[arg(
        long,
        default_value = "drumbrute-patterns.json",
        env = "DRUMBRUTE_PATTERNS_FILE"
    )]
    patterns_file: PathBuf,

    /// Optional UDP OSC target (HOST:PORT, e.g. 127.0.0.1:7000) for hit, bar, and transport triggers
    #[arg(long, env = "DRUMBRUTE_OSC_TARGET")]
    osc_target: Option<String>,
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
            Err(e) => eprintln!("Error listing MIDI output ports: {e}"),
        }
        match MidirInput::list_ports() {
            Ok(ports) if ports.is_empty() => println!("No MIDI input ports found."),
            Ok(ports) => {
                println!("Available MIDI input ports:");
                for (i, p) in ports.iter().enumerate() {
                    println!("  [{i}] {p}");
                }
            }
            Err(e) => eprintln!("Error listing MIDI input ports: {e}"),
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

    let send_clock = if cli.clock_source == ClockSource::Drumbrute && cli.send_clock {
        eprintln!("Warning: --send-clock ignored in --clock-source=drumbrute mode to prevent MIDI clock loops.");
        false
    } else {
        cli.send_clock
    };

    let link = Some(Arc::new(LinkBridge::new_with_enabled(
        cli.bpm,
        cli.clock_source != ClockSource::Internal,
    )));

    let (_midi_in_guard, midi_in_name, input_rx) = if cli.dry_run {
        if cli.clock_source == ClockSource::Drumbrute {
            let (_tx, rx) = mpsc::channel::<MidiInputMsg>();
            (None, Some("dry-run-in".to_string()), Some(rx))
        } else {
            (None, None, None)
        }
    } else {
        let (tx, rx) = mpsc::channel::<MidiInputMsg>();
        let filter = cli.midi_in_port.as_deref().or(cli.midi_port.as_deref());
        match MidirInput::connect(filter, tx) {
            Ok(input) => {
                let name = input.port_name().to_string();
                (Some(input), Some(name), Some(rx))
            }
            Err(e) if cli.clock_source == ClockSource::Drumbrute => return Err(e.into()),
            Err(e) => {
                eprintln!("Note: DrumBrute MIDI input listener inactive ({e}).");
                (None, None, None)
            }
        }
    };

    let seq = SequencerHandle::with_clock(
        cli.bpm,
        drum_map,
        sink,
        send_clock,
        cli.clock_source,
        link,
        midi_in_name,
    );
    let _seq_thread = seq.spawn_loop(input_rx);

    if cli.autostart {
        seq.play();
    }

    let pattern_store = Arc::new(Mutex::new(PatternStore::load(cli.patterns_file.clone())?));

    if let Some(target) = &cli.osc_target {
        let _osc_task = osc::spawn_osc_bridge(seq.clone(), target.clone()).await?;
    }

    if cli.mcp_stdio {
        mcp::run_stdio_loop(seq, pattern_store).await?;
        return Ok(());
    }

    let http_client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(60))
        .build()?;

    let app_state = AppState {
        seq: seq.clone(),
        patterns: pattern_store,
        llm_url: cli.llm_url.clone(),
        llm_model: cli.llm_model.clone(),
        http_client,
    };

    let router = build_router(app_state);
    let listener = tokio::net::TcpListener::bind(&cli.listen).await?;
    let snap = seq.snapshot();
    eprintln!("drumbrute-mcp listening on http://{}", cli.listen);
    eprintln!("  Phone/DJ Web UI : http://{}/", cli.listen);
    eprintln!("  HTTP MCP endpoint: http://{}/mcp", cli.listen);
    eprintln!("  Patterns library : {}", cli.patterns_file.display());
    eprintln!("  MIDI out port    : {}", snap.midi_port);
    if let Some(in_port) = &snap.midi_in_port {
        let note = if snap.clock_source == ClockSource::Drumbrute {
            " (Set DrumBrute Sync=Internal)"
        } else {
            " (Pads / Roller CC 9 / MMC Record)"
        };
        eprintln!("  MIDI in port     : {in_port}{note}");
    }
    eprintln!("  Clock source     : {:?}", snap.clock_source);
    eprintln!("  LLM endpoint     : {} ({})", cli.llm_url, cli.llm_model);
    if let Some(target) = &cli.osc_target {
        eprintln!("  OSC hit target   : udp://{target}");
    }

    axum::serve(listener, router).await?;
    Ok(())
}
