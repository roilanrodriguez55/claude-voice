use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sherpa_onnx::{GenerationConfig, OfflineTts, OfflineTtsConfig, OfflineTtsModelConfig, OfflineTtsSupertonicModelConfig};

pub struct Tts {
    engine: OfflineTts,
}

/// `<name>.onnx` (original release) or `<name>.int8.onnx` (sherpa-onnx package).
pub fn onnx(dir: &Path, name: &str) -> PathBuf {
    let plain = dir.join(format!("{name}.onnx"));
    if plain.is_file() { plain } else { dir.join(format!("{name}.int8.onnx")) }
}

impl Tts {
    /// `dir` must hold a Supertonic 3 model: four onnx, `tts.json`, `unicode_indexer.bin` and `voice.bin`.
    pub fn new(dir: &Path) -> Result<Tts, String> {
        let path = |p: PathBuf| Some(p.to_string_lossy().into_owned());
        let config = OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                supertonic: OfflineTtsSupertonicModelConfig {
                    duration_predictor: path(onnx(dir, "duration_predictor")),
                    text_encoder: path(onnx(dir, "text_encoder")),
                    vector_estimator: path(onnx(dir, "vector_estimator")),
                    vocoder: path(onnx(dir, "vocoder")),
                    tts_json: path(dir.join("tts.json")),
                    unicode_indexer: path(dir.join("unicode_indexer.bin")),
                    voice_style: path(dir.join("voice.bin")),
                },
                num_threads: 4,
                ..Default::default()
            },
            ..Default::default()
        };

        let engine = OfflineTts::create(&config)
            .ok_or_else(|| format!("no se pudo cargar el modelo en {}", dir.display()))?;
        Ok(Tts { engine })
    }

    pub fn sample_rate(&self) -> u32 {
        self.engine.sample_rate() as u32
    }

    pub fn synth(&self, text: &str) -> Result<Vec<f32>, String> {
        let gen_cfg = GenerationConfig {
            speed: 1.0,
            sid: 5, // M1: voice.bin holds F1..F5, M1..M5
            extra: Some(HashMap::from([("lang".to_string(), "es".into())])),
            ..Default::default()
        };
        let audio = self
            .engine
            .generate_with_config(text, &gen_cfg, None::<fn(&[f32], f32) -> bool>)
            .ok_or_else(|| "la sintesis devolvio nada".to_string())?;
        let samples = audio.samples().to_vec();
        if samples.is_empty() {
            return Err("la sintesis devolvio audio vacio".into());
        }
        Ok(samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn tts_synth() {
        let home = std::env::var("HOME").unwrap();
        let dir = PathBuf::from(home).join(".local/share/claude-voice/models/tts-supertonic-3");
        let tts = Tts::new(&dir).expect("cargar modelo");
        let rate = tts.sample_rate();
        let samples = tts.synth("hola, como estas").expect("sintetizar");

        assert!(rate > 0);
        let seconds = samples.len() as f32 / rate as f32;
        println!("sample_rate={rate} muestras={} duracion={seconds:.2}s", samples.len());
        assert!(seconds > 0.5);

        let out = std::env::temp_dir().join("cv-tts-synth.wav");
        assert!(sherpa_onnx::write(out.to_str().unwrap(), &samples, rate as i32));
    }
}
