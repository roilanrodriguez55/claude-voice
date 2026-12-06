# voice-chat

Mod de Claude Code para conversar por voz en tiempo real con modelos locales. Escribe `/voz` para activar el micro y `/voz off` para apagarlo. Claude responde en el chat y lee un resumen hablado de una o dos frases con su herramienta `say`.

Necesita el motor Rust `claude-voice-engine`. La guía completa (requisitos, motor, modelos, uso y problemas frecuentes) está en el [README del repositorio](../README.md).

```text
cargo install --git https://github.com/roilanrodriguez55/claude-voice claude-voice-engine
/plugin install voice-chat --marketplace roilanrodriguez55/claude-voice
```
