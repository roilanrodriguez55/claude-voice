use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};
use std::path::Path;

/// Samples per window the caller feeds (32 ms at 16 kHz).
pub const WINDOW: usize = 512;

/// Silero voice activity detection over 16 kHz mono PCM.
pub struct Vad(VoiceActivityDetector);

impl Vad {
    /// `silence_s` is how long you must stay quiet before the phrase counts as finished.
    pub fn new(model: &Path, silence_s: f32) -> Result<Vad, String> {
        let config = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(model.display().to_string()),
                threshold: 0.5,
                min_silence_duration: silence_s,
                min_speech_duration: 0.25,
                window_size: WINDOW as i32,
                ..Default::default()
            },
            sample_rate: 16_000,
            num_threads: 1,
            provider: Some("cpu".into()),
            ..Default::default()
        };
        VoiceActivityDetector::create(&config, 30.0)
            .map(Vad)
            .ok_or_else(|| format!("could not load the VAD model at {}", model.display()))
    }

    /// Feeds one window and returns a finished speech segment when the detector closes one.
    pub fn accept(&self, chunk: &[f32]) -> Option<Vec<f32>> {
        self.0.accept_waveform(chunk);
        let segment = self.0.front()?;
        let samples = segment.samples().to_vec();
        self.0.pop();
        Some(samples)
    }

    /// True while speech is being detected, before the segment is closed.
    pub fn is_speech(&self) -> bool {
        self.0.detected()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn vad_silence() {
        let home = std::env::var("HOME").expect("HOME is set");
        let model = Path::new(&home).join(".local/share/claude-voice/models/silero_vad.onnx");
        let vad = Vad::new(&model, 0.5).expect("the VAD model loads");
        let silence = vec![0.0f32; 32_000];
        for chunk in silence.chunks(WINDOW) {
            assert!(vad.accept(chunk).is_none());
        }
        assert!(!vad.is_speech());
    }
}
