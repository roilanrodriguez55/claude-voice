# Changelog

Versiones según [SemVer](https://semver.org/lang/es/). La versión vive en `engine/Cargo.toml` y `plugin/.claude-plugin/plugin.json`; `scripts/release.sh` las mantiene iguales.

## Sin publicar

- La voz pasa de Piper a Supertonic 3 (voz M1, español). Hay que tener el modelo nuevo (`models download tts`, ~123 MB); una ruta `--tts` o `CLAUDE_VOICE_TTS_DIR` que apunte a un modelo Piper ya no sirve.
- La herramienta `say` solo se registra al activar `/voz`; `scripts/bench.sh` comprueba que no se llame sin voz y el release lo ejecuta.
- Con bocinas, el bot ya no se contesta solo: se descarta la frase que empieza mientras habla o hasta 1,2 s después, y la que repite lo que acaba de decir. Evento nuevo `echo_dropped` en `PROTOCOL.md`.
- Sin pausas largas entre oraciones: se sintetiza la siguiente mientras suena la actual.

## 0.1.0

Primera versión.

- Plugin `voice-chat` para Claude Code (`/voz`): hablas, tu frase se transcribe y se envía como prompt; Claude responde con voz.
- Motor local en Rust: Parakeet (transcripción), Piper (voz) y Silero VAD, sin enviar audio a servicios externos.
- Panel con barra de nivel, marca del umbral y número del nivel, y botón Calibrar que mide el ruido de fondo.
- Pausa antes de dar la frase por terminada, ajustable en vivo (`-` y `+` o `/voz --silence MS`, 500 ms por defecto).
- Umbral y pausa se guardan entre sesiones.
- Interrumpir al bot hablando encima ya no muestra el falso error "Broken pipe".
