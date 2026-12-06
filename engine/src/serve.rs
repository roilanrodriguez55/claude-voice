use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;

use crate::audio::{Capture, EchoCancel, Player};
use crate::chunker::SentenceChunker;
use crate::stt::Stt;
use crate::tts::Tts;
use crate::vad::{Vad, WINDOW};

const BARGE_IN_CHUNKS: u32 = 8;
/// Chunks (32 ms each) the gate stays open after the level drops, so word endings are not cut.
const GATE_HOLD_CHUNKS: u32 = 10;

static STDOUT_BROKEN: AtomicBool = AtomicBool::new(false);

/// One JSON line on stdout, flushed. A broken pipe is remembered so the main loop can shut down.
fn emit(v: Value) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{v}").and_then(|_| out.flush()).is_err() {
        STDOUT_BROKEN.store(true, SeqCst);
    }
}

fn state(s: &str) {
    emit(json!({"type": "state", "state": s}));
}

/// Counts consecutive speech chunks while speaking; true once `BARGE_IN_CHUNKS` is reached.
fn barge_in(busy: bool, run: &mut u32, is_speech: bool) -> bool {
    if !(busy && is_speech) {
        *run = 0;
        return false;
    }
    *run += 1;
    if *run >= BARGE_IN_CHUNKS {
        *run = 0;
        return true;
    }
    false
}

/// True while the mic level is at or above `threshold`, or within the hold time after it.
fn gate(level: f32, threshold: f32, hold: &mut u32) -> bool {
    if level >= threshold {
        *hold = GATE_HOLD_CHUNKS;
        return true;
    }
    *hold = hold.saturating_sub(1);
    *hold > 0
}

/// Quiet time that ends a phrase, in seconds; 100 ms to 5 s.
fn silence_secs(ms: f32) -> f32 {
    ms.clamp(100.0, 5000.0) / 1000.0
}

#[derive(Debug, PartialEq)]
enum Cmd {
    Speak(String),
    StopSpeech,
    SetThreshold(f32),
    SetSilence(f32),
    Shutdown,
}

fn parse_cmd(line: &str) -> Result<Cmd, String> {
    let v: Value = serde_json::from_str(line).map_err(|e| format!("invalid json: {e}"))?;
    match v["cmd"].as_str() {
        Some("speak") => v["text"].as_str().map(|t| Cmd::Speak(t.into())).ok_or("speak needs text".into()),
        Some("stop_speech") => Ok(Cmd::StopSpeech),
        Some("set_threshold") => v["v"].as_f64().map(|t| Cmd::SetThreshold(t as f32)).ok_or("set_threshold needs v".into()),
        Some("set_silence") => v["v"].as_f64().map(|t| Cmd::SetSilence(t as f32)).ok_or("set_silence needs v".into()),
        Some("shutdown") => Ok(Cmd::Shutdown),
        _ => Err("unknown cmd".into()),
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn model_path(args: &[String], flag_name: &str, env: &str, default: &str) -> PathBuf {
    flag(args, flag_name)
        .or_else(|| std::env::var(env).ok())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
            let data = std::env::var_os("XDG_DATA_HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".local/share"));
            data.join(default)
        })
}

/// Reads a 16 kHz mono 16-bit PCM wav into f32 samples.
fn read_wav(path: &str) -> Result<Vec<f32>, String> {
    let b = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    if b.len() < 12 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(format!("{path}: not a wav file"));
    }
    let mut pos = 12;
    let mut fmt_ok = false;
    while pos + 8 <= b.len() {
        let id = &b[pos..pos + 4];
        let len = u32::from_le_bytes(b[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = &b[pos + 8..(pos + 8 + len).min(b.len())];
        if id == b"fmt " && body.len() >= 16 {
            let u16_at = |i: usize| u16::from_le_bytes([body[i], body[i + 1]]);
            let rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            fmt_ok = u16_at(0) == 1 && u16_at(2) == 1 && rate == 16_000 && u16_at(14) == 16;
        } else if id == b"data" {
            if !fmt_ok {
                return Err(format!("{path}: need 16 kHz mono 16-bit PCM"));
            }
            return Ok(body.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0).collect());
        }
        pos += 8 + len + (len & 1);
    }
    Err(format!("{path}: no data chunk"))
}

/// Feeds the wav as mic chunks plus ~1 s of silence, then an empty chunk as end marker, then stays alive.
fn feed_wav(samples: Vec<f32>) -> mpsc::Receiver<Vec<f32>> {
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(async move {
        let mut samples = samples;
        samples.resize(samples.len().div_ceil(WINDOW) * WINDOW + 32 * WINDOW, 0.0);
        for c in samples.chunks(WINDOW) {
            if tx.send(c.to_vec()).await.is_err() {
                return;
            }
        }
        let _ = tx.send(Vec::new()).await;
        std::future::pending::<()>().await; // keep the channel open
    });
    rx
}

struct Speech {
    tx: mpsc::UnboundedSender<(u64, String)>,
    epoch: Arc<AtomicU64>,
    pending: Arc<AtomicUsize>,
    player: Arc<Player>,
}

impl Speech {
    fn speak(&self, text: &str) {
        let mut ch = SentenceChunker::default();
        let mut sentences = ch.push(text);
        sentences.extend(ch.finish());
        for s in sentences {
            if self.pending.fetch_add(1, SeqCst) == 0 {
                state("speaking");
            }
            let _ = self.tx.send((self.epoch.load(SeqCst), s));
        }
    }

    fn busy(&self) -> bool {
        self.pending.load(SeqCst) > 0
    }

    /// Stops playback and drops everything queued. Returns whether something was playing or queued.
    fn stop(&self) -> bool {
        let was = self.busy();
        self.epoch.fetch_add(1, SeqCst);
        self.pending.store(0, SeqCst);
        self.player.stop();
        was
    }
}

async fn speaker(
    mut rx: mpsc::UnboundedReceiver<(u64, String)>,
    tts: Arc<Tts>,
    epoch: Arc<AtomicU64>,
    pending: Arc<AtomicUsize>,
    player: Arc<Player>,
    no_audio_out: bool,
) {
    while let Some((ep, sentence)) = rx.recv().await {
        if ep != epoch.load(SeqCst) {
            continue;
        }
        let t = tts.clone();
        let samples = match tokio::task::spawn_blocking(move || t.synth(&sentence)).await {
            Ok(Ok(s)) => s,
            Ok(Err(message)) => {
                emit(json!({"type": "error", "message": message}));
                Vec::new()
            }
            Err(_) => Vec::new(),
        };
        if !no_audio_out && !samples.is_empty() {
            while player.is_playing() && ep == epoch.load(SeqCst) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            if ep == epoch.load(SeqCst) {
                // stop() kills the player on barge-in, which breaks the pipe mid-write: not an error.
                if let Err(e) = player.play(samples).await {
                    if ep == epoch.load(SeqCst) {
                        emit(json!({"type": "error", "message": e.to_string()}));
                    }
                }
            }
        }
        if ep != epoch.load(SeqCst) {
            continue;
        }
        if pending.fetch_sub(1, SeqCst) == 1 {
            while player.is_playing() && ep == epoch.load(SeqCst) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            if ep == epoch.load(SeqCst) && pending.load(SeqCst) == 0 {
                emit(json!({"type": "speech_done"}));
                state("listening");
            }
        }
    }
}

async fn handle_conn(stream: UnixStream, cmds: mpsc::UnboundedSender<Cmd>) {
    let (r, mut w) = stream.into_split();
    let mut line = String::new();
    if BufReader::new(r).read_line(&mut line).await.is_err() {
        return;
    }
    let (reply, cmd) = match parse_cmd(&line) {
        Ok(c) => (json!({"ok": true}), Some(c)),
        Err(e) => (json!({"ok": false, "error": e}), None),
    };
    let _ = w.write_all(format!("{reply}\n").as_bytes()).await;
    let _ = w.shutdown().await;
    if let Some(c) = cmd {
        let _ = cmds.send(c);
    }
}

pub async fn run(args: &[String]) -> i32 {
    let Some(socket) = flag(args, "--socket") else {
        eprintln!("serve: --socket PATH is required");
        return 2;
    };
    let mut threshold: f32 = flag(args, "--threshold").and_then(|t| t.parse().ok()).unwrap_or(0.05);
    let silence_ms = flag(args, "--silence").and_then(|t| t.parse::<f32>().ok()).unwrap_or(500.0);
    let input_wav = flag(args, "--input-wav");
    let exit_after_input = args.iter().any(|a| a == "--exit-after-input");
    let no_audio_out = args.iter().any(|a| a == "--no-audio-out");
    let stt_p = model_path(args, "--stt", "CLAUDE_VOICE_STT_DIR", "claude-voice/models/parakeet-tdt-0.6b-v3-int8");
    let tts_p = model_path(args, "--tts", "CLAUDE_VOICE_TTS_DIR", "claude-voice/models/tts-es-davefx-medium");
    let vad_p = model_path(args, "--vad", "CLAUDE_VOICE_VAD_MODEL", "claude-voice/models/silero_vad.onnx");

    state("loading");
    let wav = match input_wav.as_deref().map(read_wav).transpose() {
        Ok(w) => w,
        Err(message) => {
            emit(json!({"type": "error", "message": message}));
            return 1;
        }
    };
    let vad_load = vad_p.clone();
    let load = tokio::task::spawn_blocking(move || -> Result<_, String> {
        Ok((Vad::new(&vad_load, silence_secs(silence_ms))?, Stt::new(&stt_p)?, Tts::new(&tts_p)?))
    });
    let (mut vad, stt, tts) = match load.await {
        Ok(Ok(m)) => m,
        Ok(Err(message)) => {
            emit(json!({"type": "error", "message": message}));
            return 1;
        }
        Err(e) => {
            emit(json!({"type": "error", "message": e.to_string()}));
            return 1;
        }
    };
    let (stt, tts) = (Arc::new(stt), Arc::new(tts));

    // Echo cancel only matters with a real mic and speakers.
    let ec = if wav.is_none() && !no_audio_out { EchoCancel::load() } else { None };
    let player = Arc::new(Player::new(tts.sample_rate(), ec.as_ref().map(|e| e.sink())));
    let (capture, mut rx) = match wav {
        Some(w) => (None, feed_wav(w)),
        None => match Capture::start(ec.as_ref().map(|e| e.source())) {
            Ok((c, rx)) => (Some(c), rx),
            Err(e) => {
                emit(json!({"type": "error", "message": format!("could not start capture: {e}")}));
                return 1;
            }
        },
    };

    let _ = std::fs::remove_file(&socket);
    let listener = match UnixListener::bind(&socket) {
        Ok(l) => l,
        Err(e) => {
            emit(json!({"type": "error", "message": format!("could not bind {socket}: {e}")}));
            return 1;
        }
    };
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600));
    }
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            tokio::spawn(handle_conn(s, cmd_tx.clone()));
        }
    });

    let (sp_tx, sp_rx) = mpsc::unbounded_channel();
    let speech = Speech { tx: sp_tx, epoch: Arc::default(), pending: Arc::default(), player: player.clone() };
    tokio::spawn(speaker(sp_rx, tts, speech.epoch.clone(), speech.pending.clone(), player, no_audio_out));

    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
    emit(json!({"type": "ready"}));
    state("listening");

    let (mut run, mut hold, mut last_level) = (0u32, 0u32, Instant::now());
    let silence = vec![0.0f32; WINDOW];
    loop {
        if STDOUT_BROKEN.load(SeqCst) {
            break;
        }
        let chunk = tokio::select! {
            c = rx.recv() => match c {
                Some(c) => c,
                None => {
                    emit(json!({"type": "error", "message": "audio capture ended"}));
                    break;
                }
            },
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(Cmd::Speak(t)) => speech.speak(&t),
                    Some(Cmd::StopSpeech) => {
                        if speech.stop() {
                            state("listening");
                        }
                    }
                    Some(Cmd::SetThreshold(v)) => threshold = v.clamp(0.0, 1.0),
                    // A new detector: the phrase in progress, if any, is dropped.
                    Some(Cmd::SetSilence(ms)) => match Vad::new(&vad_p, silence_secs(ms)) {
                        Ok(v) => vad = v,
                        Err(message) => emit(json!({"type": "error", "message": message})),
                    },
                    Some(Cmd::Shutdown) | None => break,
                }
                continue;
            }
            _ = async { match term.as_mut() { Some(t) => { t.recv().await; } None => std::future::pending().await } } => break,
        };
        if chunk.is_empty() {
            // end of --input-wav; transcription of earlier chunks already finished
            if exit_after_input {
                break;
            }
            continue;
        }

        let level = ((chunk.iter().map(|x| x * x).sum::<f32>() / chunk.len() as f32).sqrt() * 8.0).clamp(0.0, 1.0);
        if last_level.elapsed() >= Duration::from_millis(66) {
            last_level = Instant::now();
            emit(json!({"type": "level", "v": level}));
        }
        let segment = vad.accept(if gate(level, threshold, &mut hold) { &chunk } else { &silence });

        // Voice over the speech interrupts it: sustained speech, or a phrase the VAD closed.
        // No vad.reset(): the captured phrase is kept and transcribed below.
        let busy = speech.busy();
        if barge_in(busy, &mut run, vad.is_speech()) || (busy && segment.is_some()) {
            speech.stop();
            emit(json!({"type": "barge_in"}));
            state("listening");
        }

        let Some(segment) = segment else { continue };
        state("transcribing");
        let stt = stt.clone();
        let text = match tokio::task::spawn_blocking(move || stt.transcribe(&segment)).await {
            Ok(Ok(t)) => t.trim().to_string(),
            Ok(Err(message)) => {
                emit(json!({"type": "error", "message": message}));
                String::new()
            }
            Err(_) => String::new(),
        };
        if !text.is_empty() {
            emit(json!({"type": "user", "text": text}));
        }
        state(if speech.busy() { "speaking" } else { "listening" });
    }

    speech.stop();
    drop(capture);
    drop(ec);
    let _ = std::fs::remove_file(&socket);
    state("stopped");
    0
}

pub async fn send(args: &[String]) -> i32 {
    let (Some(msg), Some(socket)) = (args.first(), flag(args, "--socket").or_else(|| std::env::var("CLAUDE_VOICE_SOCKET").ok())) else {
        eprintln!("usage: send '<json>' [--socket PATH]");
        return 2;
    };
    let res = async {
        let stream = UnixStream::connect(&socket).await?;
        let (r, mut w) = stream.into_split();
        w.write_all(format!("{msg}\n").as_bytes()).await?;
        let mut line = String::new();
        BufReader::new(r).read_line(&mut line).await?;
        Ok::<_, std::io::Error>(line)
    }
    .await;
    match res {
        Ok(line) => {
            print!("{line}");
            let ok = serde_json::from_str::<Value>(&line).is_ok_and(|v| v["ok"] == true);
            if ok { 0 } else { 1 }
        }
        Err(e) => {
            eprintln!("send: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_opens_above_threshold_and_holds_then_closes() {
        let mut hold = 0;
        assert!(!gate(0.02, 0.1, &mut hold));
        assert!(gate(0.2, 0.1, &mut hold));
        for _ in 0..(GATE_HOLD_CHUNKS - 1) {
            assert!(gate(0.0, 0.1, &mut hold));
        }
        assert!(!gate(0.0, 0.1, &mut hold));
    }

    #[test]
    fn barge_in_fires_after_eight_consecutive_speech_chunks() {
        let mut run = 0;
        for _ in 0..7 {
            assert!(!barge_in(true, &mut run, true));
        }
        assert!(barge_in(true, &mut run, true));
        assert!(!barge_in(true, &mut run, false));
        assert!(!barge_in(false, &mut run, true));
    }

    #[test]
    fn parses_commands() {
        assert_eq!(parse_cmd(r#"{"cmd":"speak","text":"hi"}"#), Ok(Cmd::Speak("hi".into())));
        assert_eq!(parse_cmd(r#"{"cmd":"set_threshold","v":0.1}"#), Ok(Cmd::SetThreshold(0.1)));
        assert_eq!(parse_cmd(r#"{"cmd":"set_silence","v":800}"#), Ok(Cmd::SetSilence(800.0)));
        assert_eq!(silence_secs(10.0), 0.1);
        assert_eq!(parse_cmd(r#"{"cmd":"shutdown"}"#), Ok(Cmd::Shutdown));
        assert!(parse_cmd(r#"{"cmd":"speak"}"#).is_err());
        assert!(parse_cmd("nope").is_err());
    }
}
