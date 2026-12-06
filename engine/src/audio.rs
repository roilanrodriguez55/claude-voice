//! Audio capture and playback through the PulseAudio/PipeWire CLIs (`parec`, `pacat`).
//! Avoids ALSA dev libraries, which the build does not have.

use std::io;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;

const CAPTURE_RATE: u32 = 16_000;
/// 32 ms at 16 kHz, the frame size Silero VAD expects.
const CHUNK_SAMPLES: usize = 512;

const EC_SOURCE: &str = "audio_voice_ec_source";
const EC_SINK: &str = "audio_voice_ec_sink";

/// PipeWire's WebRTC echo canceller (`module-echo-cancel`), so the bot's own voice from the
/// speakers is not heard as the user speaking (false barge-in). Unloaded on drop.
/// shortcut: relies on PipeWire's pulse module, a plain PulseAudio server may refuse it.
pub struct EchoCancel {
    module: Option<String>,
}

impl EchoCancel {
    /// None when the module cannot be loaded; the caller then uses the default devices.
    pub fn load() -> Option<Self> {
        let exists = |kind: &str, name: &str| {
            std::process::Command::new("pactl")
                .args(["list", "short", kind])
                .output()
                .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(name))
        };
        if exists("sources", EC_SOURCE) && exists("sinks", EC_SINK) {
            return Some(EchoCancel { module: None }); // left by an earlier run, reuse it
        }
        let out = std::process::Command::new("pactl")
            .args([
                "load-module",
                "module-echo-cancel",
                "aec_method=webrtc",
                "use_master_format=1",
                &format!("source_name={EC_SOURCE}"),
                &format!("sink_name={EC_SINK}"),
            ])
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        Some(EchoCancel { module: Some(String::from_utf8_lossy(&out.stdout).trim().to_string()) })
    }

    pub fn source(&self) -> &'static str {
        EC_SOURCE
    }

    pub fn sink(&self) -> &'static str {
        EC_SINK
    }
}

impl Drop for EchoCancel {
    fn drop(&mut self) {
        // A reused module (module None) was left by an earlier run: find it so it does not stay loaded.
        let id = self.module.clone().or_else(|| {
            let out = std::process::Command::new("pactl").args(["list", "short", "modules"]).output().ok()?;
            echo_module_id(&String::from_utf8_lossy(&out.stdout))
        });
        if let Some(id) = id {
            let _ = std::process::Command::new("pactl").args(["unload-module", &id]).status();
        }
    }
}

/// Id of the echo-cancel module that owns our source, from `pactl list short modules`.
fn echo_module_id(listing: &str) -> Option<String> {
    listing
        .lines()
        .find(|l| l.contains("module-echo-cancel") && l.contains(EC_SOURCE))
        .and_then(|l| l.split_whitespace().next())
        .map(str::to_owned)
}

/// Owns the `parec` process. Dropping it kills the process.
pub struct Capture {
    _child: Child,
}

impl Capture {
    pub fn start(device: Option<&str>) -> io::Result<(Capture, mpsc::Receiver<Vec<f32>>)> {
        let rate = format!("--rate={CAPTURE_RATE}");
        let mut child = Command::new("parec")
            .args(["--format=float32le", rate.as_str(), "--channels=1", "--latency-msec=30"])
            .args(device.map(|d| format!("--device={d}")))
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdout = child.stdout.take().expect("stdout is piped");
        let (tx, rx) = mpsc::channel(64);
        tokio::spawn(async move {
            let mut buf = vec![0u8; CHUNK_SAMPLES * 4];
            while stdout.read_exact(&mut buf).await.is_ok() {
                let chunk = buf
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                    .collect();
                if tx.send(chunk).await.is_err() {
                    break;
                }
            }
        });
        Ok((Capture { _child: child }, rx))
    }
}

#[derive(Default)]
struct PlayerState {
    child: Option<Child>,
    ends_at: Option<Instant>,
}

/// Plays mono f32 samples through one long-lived `pacat` process.
pub struct Player {
    sample_rate: u32,
    device: Option<String>,
    state: Mutex<PlayerState>,
}

impl Player {
    pub fn new(sample_rate: u32, device: Option<&str>) -> Self {
        Player { sample_rate, device: device.map(String::from), state: Mutex::new(PlayerState::default()) }
    }

    /// Writes the samples to `pacat`, starting it on first use. Calls must not overlap.
    pub async fn play(&self, samples: Vec<f32>) -> io::Result<()> {
        let mut stdin = {
            let mut st = self.state.lock().unwrap();
            if st.child.is_none() {
                st.child = Some(self.spawn()?);
            }
            st.child
                .as_mut()
                .and_then(|c| c.stdin.take())
                .ok_or_else(|| io::Error::other("playback already in progress"))?
        };

        let duration = Duration::from_secs_f32(samples.len() as f32 / self.sample_rate as f32);
        {
            let mut st = self.state.lock().unwrap();
            let now = Instant::now();
            st.ends_at = Some(st.ends_at.unwrap_or(now).max(now) + duration);
        }

        let res = stdin.write_all(&to_s16le(&samples)).await;

        // stop() may have killed the process during the write; then the stdin is dropped.
        if let Some(c) = self.state.lock().unwrap().child.as_mut() {
            c.stdin = Some(stdin);
        }
        res
    }

    pub fn is_playing(&self) -> bool {
        let st = self.state.lock().unwrap();
        st.ends_at.is_some_and(|t| Instant::now() < t)
    }

    /// Kills `pacat` at once, dropping queued audio. The next `play` starts a new one.
    pub fn stop(&self) {
        let mut st = self.state.lock().unwrap();
        st.child = None; // kill_on_drop
        st.ends_at = None;
    }

    fn spawn(&self) -> io::Result<Child> {
        let rate = format!("--rate={}", self.sample_rate);
        Command::new("pacat")
            .args(["--playback", "--format=s16le", rate.as_str(), "--channels=1", "--latency-msec=50"])
            .args(self.device.as_ref().map(|d| format!("--device={d}")))
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
    }
}

fn to_s16le(samples: &[f32]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|s| ((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_our_echo_module_id() {
        let listing = "536870913\tmodule-null-sink\tsink_name=x\n\
                       536870920\tmodule-echo-cancel\taec_method=webrtc source_name=audio_voice_ec_source sink_name=audio_voice_ec_sink\n";
        assert_eq!(echo_module_id(listing).as_deref(), Some("536870920"));
        assert_eq!(echo_module_id("536870913\tmodule-null-sink\tsink_name=x\n"), None);
    }

    #[test]
    fn to_s16le_clamps_and_scales() {
        let bytes = to_s16le(&[-2.0, -1.0, 0.0, 0.5, 1.0, 2.0]);
        let vals: Vec<i16> = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        assert_eq!(vals, vec![-32767, -32767, 0, 16383, 32767, 32767]);
    }

    #[tokio::test]
    #[ignore = "needs a running PulseAudio/PipeWire server and pacat"]
    async fn plays_sine_wave() {
        let rate = 16_000;
        let samples: Vec<f32> = (0..rate * 3 / 10)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin() * 0.3)
            .collect();
        let player = Player::new(rate, None);
        player.play(samples).await.unwrap();
        assert!(player.is_playing());
        // Keep the player alive until pacat has played the 0.3 s buffer.
        std::thread::sleep(Duration::from_millis(400));
        player.stop();
    }
}
