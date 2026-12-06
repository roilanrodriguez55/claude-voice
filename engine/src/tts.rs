use std::path::Path;

use sherpa_onnx::{GenerationConfig, OfflineTts, OfflineTtsConfig, OfflineTtsModelConfig, OfflineTtsVitsModelConfig};

pub struct Tts {
    engine: OfflineTts,
}

impl Tts {
    /// `dir` must hold one `*.onnx` model, `tokens.txt` and `espeak-ng-data/`.
    pub fn new(dir: &Path) -> Result<Tts, String> {
        let mut models = std::fs::read_dir(dir)
            .map_err(|e| format!("leer {}: {e}", dir.display()))?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|ext| ext == "onnx"));
        let model = models
            .next()
            .ok_or_else(|| format!("no hay *.onnx en {}", dir.display()))?;
        if models.next().is_some() {
            return Err(format!("hay mas de un *.onnx en {}", dir.display()));
        }

        let config = OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                vits: OfflineTtsVitsModelConfig {
                    model: Some(model.to_string_lossy().into_owned()),
                    tokens: Some(dir.join("tokens.txt").to_string_lossy().into_owned()),
                    data_dir: Some(dir.join("espeak-ng-data").to_string_lossy().into_owned()),
                    noise_scale: 0.667,
                    noise_scale_w: 0.8,
                    length_scale: 1.0,
                    ..Default::default()
                },
                num_threads: 2,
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
            sid: 0,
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
    use std::path::PathBuf;

    #[test]
    #[ignore]
    fn tts_synth() {
        let home = std::env::var("HOME").unwrap();
        let dir = PathBuf::from(home).join(".local/share/dev.roilan.roy-dot/models/tts-es-davefx-medium");
        let tts = Tts::new(&dir).expect("cargar modelo");
        let rate = tts.sample_rate();
        let samples = tts.synth("hola, como estas").expect("sintetizar");

        assert!(rate > 0);
        let seconds = samples.len() as f32 / rate as f32;
        println!("sample_rate={rate} muestras={} duracion={seconds:.2}s", samples.len());
        assert!(seconds > 0.5);

        let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hola_piper.wav");
        std::fs::create_dir_all(out.parent().unwrap()).unwrap();
        assert!(sherpa_onnx::write(out.to_str().unwrap(), &samples, rate as i32));
    }
}
