use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig};
use std::path::Path;

/// NVIDIA Parakeet TDT 0.6B v3 (int8) through sherpa-onnx, offline, on the CPU.
pub struct Stt(OfflineRecognizer);

impl Stt {
    pub fn new(dir: &Path) -> Result<Stt, String> {
        let path = |name: &str| Some(dir.join(name).display().to_string());
        let mut config = OfflineRecognizerConfig::default();
        config.model_config.transducer = OfflineTransducerModelConfig {
            encoder: path("encoder.int8.onnx"),
            decoder: path("decoder.int8.onnx"),
            joiner: path("joiner.int8.onnx"),
        };
        config.model_config.tokens = path("tokens.txt");
        config.model_config.model_type = Some("nemo_transducer".into());
        config.model_config.provider = Some("cpu".into());
        config.model_config.num_threads = 4;
        config.decoding_method = Some("greedy_search".into());
        config.feat_config.sample_rate = 16_000;
        config.feat_config.feature_dim = 80;
        OfflineRecognizer::create(&config)
            .map(Stt)
            .ok_or_else(|| format!("could not load the STT model in {}", dir.display()))
    }

    /// Transcribes 16 kHz mono samples. Blocks while decoding.
    pub fn transcribe(&self, samples: &[f32]) -> Result<String, String> {
        let stream = self.0.create_stream();
        stream.accept_waveform(16_000, samples);
        self.0.decode(&stream);
        stream
            .get_result()
            .map(|result| result.text.trim().to_string())
            .ok_or_else(|| "the STT model returned no result".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn stt_wav() {
        let home = std::env::var("HOME").expect("HOME is set");
        let dir = Path::new(&home).join(".local/share/dev.roilan.roy-dot/models/parakeet-tdt-0.6b-v3-int8");
        let wave = sherpa_onnx::Wave::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/hola.wav"))
            .expect("the fixture reads");
        assert_eq!(wave.sample_rate(), 16_000);
        let stt = Stt::new(&dir).expect("the model loads");
        let text = stt.transcribe(wave.samples()).expect("a transcript");
        eprintln!("transcript: {text}");
        assert!(text.to_lowercase().contains("hola"), "transcript was {text:?}");
    }
}
