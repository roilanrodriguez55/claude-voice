# Changelog

Versiones según [SemVer](https://semver.org/lang/es/). La versión vive en `engine/Cargo.toml` y `plugin/.claude-plugin/plugin.json`; `scripts/release.sh` las mantiene iguales.

## 0.1.0

Primera versión.

- Plugin `voice-chat` para Claude Code (`/voz`): hablas, tu frase se transcribe y se envía como prompt; Claude responde con voz.
- Motor local en Rust: Parakeet (transcripción), Piper (voz) y Silero VAD, sin enviar audio a servicios externos.
- Panel con barra de nivel, marca del umbral y número del nivel, y botón Calibrar que mide el ruido de fondo.
- Pausa antes de dar la frase por terminada, ajustable en vivo (`-` y `+` o `/voz --silence MS`, 500 ms por defecto).
- Umbral y pausa se guardan entre sesiones.
- Interrumpir al bot hablando encima ya no muestra el falso error "Broken pipe".
