use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

const MB: f64 = 1_048_576.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Stt,
    Tts,
    Vad,
}

impl Kind {
    fn parse(s: &str) -> Option<Kind> {
        match s {
            "stt" => Some(Kind::Stt),
            "tts" => Some(Kind::Tts),
            "vad" => Some(Kind::Vad),
            _ => None,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Kind::Stt => "stt",
            Kind::Tts => "tts",
            Kind::Vad => "vad",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Stt => "Parakeet TDT 0.6b v3 int8",
            Kind::Tts => "Piper ES davefx medium",
            Kind::Vad => "Silero VAD",
        }
    }

    /// Folder (stt, tts) or file (vad) name inside a models directory.
    fn entry(self) -> &'static str {
        match self {
            Kind::Stt => "parakeet-tdt-0.6b-v3-int8",
            Kind::Tts => "tts-es-davefx-medium",
            Kind::Vad => "silero_vad.onnx",
        }
    }

    /// Download size in MiB, shown when the model is not installed. stt and tts come from the
    /// Content-Length of their archives (487211443 B and 67184952 B); vad is the given size.
    fn download_mb(self) -> f64 {
        match self {
            Kind::Stt => 464.6,
            Kind::Tts => 64.1,
            Kind::Vad => 0.6,
        }
    }

    fn url(self) -> &'static str {
        match self {
            Kind::Stt => "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2",
            Kind::Tts => "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-es_ES-davefx-medium.tar.bz2",
            Kind::Vad => "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx",
        }
    }

    fn is_complete(self, p: &Path) -> bool {
        match self {
            Kind::Vad => p.is_file(),
            Kind::Stt => ["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"]
                .iter()
                .all(|f| p.join(f).is_file()),
            Kind::Tts => {
                p.join("tokens.txt").is_file()
                    && p.join("espeak-ng-data").is_dir()
                    && fs::read_dir(p).is_ok_and(|rd| {
                        rd.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".onnx")).count() == 1
                    })
            }
        }
    }
}

pub async fn run(args: &[String]) -> i32 {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    match args.first().map(String::as_str) {
        Some("status") => {
            status(args, &home, &data);
            0
        }
        Some("download") => download(args, &data).await,
        _ => {
            eprintln!("usage: claude-voice-engine models status [--json] [--stt DIR] [--tts DIR] [--vad FILE]");
            eprintln!("       claude-voice-engine models download <stt|tts|vad> [--dir DIR]");
            2
        }
    }
}

fn opt<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let i = args.iter().position(|a| a == name)?;
    args.get(i + 1).map(String::as_str)
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// First complete copy of the model: custom path, then the plugin dir, then roy-bot's dirs.
fn detect(kind: Kind, custom: Option<&Path>, data: &Path, home: &Path) -> Option<(PathBuf, &'static str)> {
    let mut cands: Vec<(PathBuf, &'static str)> = Vec::new();
    if let Some(c) = custom {
        cands.push((c.to_path_buf(), "custom"));
    }
    cands.push((data.join("claude-voice/models").join(kind.entry()), "plugin"));
    cands.push((home.join(".local/share/dev.roilan.roy-dot/models").join(kind.entry()), "roy-bot"));
    if kind == Kind::Vad {
        cands.push((home.join(".local/share/dev.roilan.audio-voice/models").join(kind.entry()), "roy-bot"));
    }
    cands.into_iter().find(|(p, _)| kind.is_complete(p))
}

fn size_bytes(p: &Path) -> u64 {
    match fs::metadata(p) {
        Ok(m) if m.is_dir() => fs::read_dir(p)
            .map(|rd| rd.flatten().map(|e| size_bytes(&e.path())).sum())
            .unwrap_or(0),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// On-disk size when found, download size otherwise, so `size_mb` is always a number.
fn size_mb(kind: Kind, found: Option<&Path>) -> f64 {
    match found {
        Some(p) => round1(size_bytes(p) as f64 / MB),
        None => kind.download_mb(),
    }
}

fn status(args: &[String], home: &Path, data: &Path) {
    let flags = [
        (Kind::Stt, "--stt", "CLAUDE_VOICE_STT_DIR"),
        (Kind::Tts, "--tts", "CLAUDE_VOICE_TTS_DIR"),
        (Kind::Vad, "--vad", "CLAUDE_VOICE_VAD_MODEL"),
    ];
    let items: Vec<Value> = flags
        .iter()
        .map(|(kind, flag, env)| {
            let custom = opt(args, flag).map(PathBuf::from).or_else(|| env_path(env));
            let found = detect(*kind, custom.as_deref(), data, home);
            let path = found.as_ref().map(|(p, _)| p.to_string_lossy().into_owned());
            let size = size_mb(*kind, found.as_ref().map(|(p, _)| p.as_path()));
            let source = found.as_ref().map(|(_, s)| *s);
            json!({
                "id": kind.id(),
                "name": kind.name(),
                "path": path,
                "found": found.is_some(),
                "size_mb": size,
                "url": kind.url(),
                "source": source,
            })
        })
        .collect();
    println!("{}", json!({"type": "models", "data_dir": data.to_string_lossy(), "items": items}));
}

async fn download(args: &[String], data: &Path) -> i32 {
    let Some(kind) = args.get(1).and_then(|s| Kind::parse(s)) else {
        eprintln!("usage: claude-voice-engine models download <stt|tts|vad> [--dir DIR]");
        return 2;
    };
    let dir = opt(args, "--dir").map(PathBuf::from).unwrap_or_else(|| data.join("claude-voice/models"));
    match fetch(kind, &dir).await {
        Ok(path) => {
            println!("{}", json!({"type": "download_done", "id": kind.id(), "path": path.to_string_lossy()}));
            0
        }
        Err(message) => {
            println!("{}", json!({"type": "error", "message": message}));
            1
        }
    }
}

/// Size of the archive from the last Content-Length after redirects, 0 when unknown.
async fn content_length(url: &str) -> u64 {
    let Ok(out) = Command::new("curl").arg("-sIL").arg(url).output().await else {
        return 0;
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<u64>().ok())?
        })
        .last()
        .unwrap_or(0)
}

async fn fetch(kind: Kind, dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let total = content_length(kind.url()).await;
    let tmp = dir.join(format!(".{}.download", kind.entry()));
    let mut child = Command::new("curl")
        .args(["-fL", "-sS", "-o"])
        .arg(&tmp)
        .arg(kind.url())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl: {e}"))?;

    let mut last = (Instant::now(), 0u64);
    let status = loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            break st;
        }
        let done = fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
        let now = Instant::now();
        let secs = now.duration_since(last.0).as_secs_f64();
        let mbps = done.saturating_sub(last.1) as f64 / MB / secs;
        last = (now, done);
        let pct = if total > 0 { (done * 100 / total).min(100) } else { 0 };
        println!(
            "{}",
            json!({
                "type": "download",
                "id": kind.id(),
                "pct": pct,
                "mb_done": round1(done as f64 / MB),
                "mb_total": round1(total as f64 / MB),
                "mbps": round1(mbps),
            })
        );
    };

    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err).await;
        }
        let _ = fs::remove_file(&tmp);
        return Err(format!("download failed: {}", err.trim()));
    }

    let res = install(kind, dir, &tmp);
    let _ = fs::remove_file(&tmp);
    res
}

/// Moves the vad file into place, or extracts the tar.bz2 and moves its single root folder.
fn install(kind: Kind, dir: &Path, archive: &Path) -> Result<PathBuf, String> {
    let dst = dir.join(kind.entry());
    if kind == Kind::Vad {
        fs::rename(archive, &dst).map_err(|e| e.to_string())?;
        return Ok(dst);
    }

    let stage = dir.join(format!(".{}.stage", kind.entry()));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let res = extract_into_place(kind, archive, &stage, &dst);
    let _ = fs::remove_dir_all(&stage);
    res.map(|_| dst)
}

fn extract_into_place(kind: Kind, archive: &Path, stage: &Path, dst: &Path) -> Result<(), String> {
    let out = std::process::Command::new("tar")
        .arg("-xjf")
        .arg(archive)
        .arg("-C")
        .arg(stage)
        .output()
        .map_err(|e| format!("tar: {e}"))?;
    if !out.status.success() {
        return Err(format!("tar: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }

    let entries: Vec<PathBuf> = fs::read_dir(stage)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .collect();
    let root = match entries.as_slice() {
        [one] if one.is_dir() => one,
        _ => return Err("unexpected archive layout: expected one root folder".into()),
    };
    if !kind.is_complete(root) {
        return Err(format!("{} archive is missing files", kind.id()));
    }

    let _ = fs::remove_dir_all(dst);
    fs::rename(root, dst).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cv-models-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn write_stt(p: &Path, files: &[&str]) {
        fs::create_dir_all(p).unwrap();
        for f in files {
            fs::write(p.join(f), b"x").unwrap();
        }
    }

    const STT_FILES: [&str; 4] = ["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"];

    #[test]
    fn complete_model_is_found() {
        let base = scratch("complete");
        let (data, home) = (base.join("data"), base.join("home"));
        let stt = data.join("claude-voice/models").join(Kind::Stt.entry());
        write_stt(&stt, &STT_FILES);
        assert_eq!(detect(Kind::Stt, None, &data, &home), Some((stt, "plugin")));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn incomplete_model_is_skipped() {
        let base = scratch("incomplete");
        let (data, home) = (base.join("data"), base.join("home"));
        let stt = data.join("claude-voice/models").join(Kind::Stt.entry());
        write_stt(&stt, &STT_FILES[..3]);
        assert_eq!(detect(Kind::Stt, None, &data, &home), None);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn size_mb_is_always_a_number() {
        let base = scratch("size");
        assert_eq!(size_mb(Kind::Stt, None), 464.6);
        assert_eq!(size_mb(Kind::Tts, None), 64.1);
        let vad = base.join("silero_vad.onnx");
        fs::write(&vad, vec![0u8; 2 * 1_048_576]).unwrap();
        assert_eq!(size_mb(Kind::Vad, Some(&vad)), 2.0);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn tts_needs_exactly_one_onnx() {
        let base = scratch("tts");
        let dir = base.join("tts");
        fs::create_dir_all(dir.join("espeak-ng-data")).unwrap();
        fs::write(dir.join("tokens.txt"), b"x").unwrap();
        fs::write(dir.join("a.onnx"), b"x").unwrap();
        assert!(Kind::Tts.is_complete(&dir));
        fs::write(dir.join("b.onnx"), b"x").unwrap();
        assert!(!Kind::Tts.is_complete(&dir));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn custom_beats_plugin_beats_roy_bot() {
        let base = scratch("priority");
        let (data, home) = (base.join("data"), base.join("home"));
        let custom = base.join("custom-stt");
        let plugin = data.join("claude-voice/models").join(Kind::Stt.entry());
        let roy = home.join(".local/share/dev.roilan.roy-dot/models").join(Kind::Stt.entry());
        write_stt(&custom, &STT_FILES);
        write_stt(&plugin, &STT_FILES);
        write_stt(&roy, &STT_FILES);

        assert_eq!(detect(Kind::Stt, Some(&custom), &data, &home), Some((custom, "custom")));
        assert_eq!(detect(Kind::Stt, None, &data, &home), Some((plugin.clone(), "plugin")));
        fs::remove_dir_all(&plugin).unwrap();
        assert_eq!(detect(Kind::Stt, None, &data, &home), Some((roy, "roy-bot")));
        let _ = fs::remove_dir_all(&base);
    }
}
