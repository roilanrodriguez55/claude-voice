# claude-voice

Conversación de voz en tiempo real con Claude Code, en la terminal y sin servicios externos de audio.

Hablas, el plugin transcribe tu voz en tu máquina y envía el texto a Claude Code como si lo hubieras escrito. Cuando Claude termina, lee en voz alta un resumen de una o dos frases y no lo escribe en el chat. Todo el audio (detección de voz, reconocimiento y síntesis) corre en local con modelos ligeros y en CPU.

> English TL;DR: a Claude Code mod (`/voz`) plus a small Rust engine that gives Claude Code a local, offline voice loop: Silero VAD, NVIDIA Parakeet speech-to-text and a Supertonic voice, all through sherpa-onnx. Spanish only for now, Linux only.

## Qué incluye

| Carpeta | Qué es |
|---|---|
| `plugin/` | El mod de Claude Code (`voice-chat`): comando `/voz`, panel, línea de estado, herramienta `say`. TypeScript. |
| `engine/` | `claude-voice-engine`, el binario Rust que captura el micro, detecta frases, transcribe y habla. |
| `PROTOCOL.md` | El contrato entre el mod y el motor (eventos JSON y comandos por socket). |

## Requisitos

- Linux con PulseAudio o PipeWire (con `pipewire-pulse`). El motor usa las herramientas `parec`, `pacat` y `pactl`.
- Claude Code 2.1.332 o posterior con la API de mods. La primera vez te pregunta si activas los mods.
- Rust (para compilar el motor), `curl` y `tar` (para descargar modelos).
- Unos 700 MB de disco para los modelos y alrededor de 1 GB de RAM libre mientras la voz está activa (estimado, Parakeet es el modelo grande).
- Audífonos, de preferencia. Con altavoces el micrófono oye al bot; el motor intenta cancelar el eco con el módulo `module-echo-cancel` de PipeWire, pero no siempre alcanza.

Probado en Linux con PipeWire y una CPU AMD Ryzen 7 sin GPU. No hay builds para Windows ni macOS.

## Instalación

1. Instala el motor (queda en `~/.cargo/bin`, que el mod busca solo):

   ```bash
   cargo install --git https://github.com/roilanrodriguez55/claude-voice claude-voice-engine
   ```

   Si prefieres clonar el repo: `cargo install --path engine`. El primer build baja las librerías de sherpa-onnx desde GitHub y tarda unos minutos.

2. Instala el plugin en Claude Code:

   ```text
   /plugin marketplace add roilanrodriguez55/claude-voice
   /plugin install voice-chat@claude-voice
   ```

   Sin marketplace, para probarlo desde una copia local: `claude --plugin-dir ./plugin`.

## Uso

Escribe `/voz` en Claude Code.

1. El mod busca los modelos. Si faltan, abre el panel **Voz** con la lista, el tamaño de cada uno y botones para elegir: descargar lo que falta, usar otra ruta o cancelar. No descarga nada sin que pulses el botón.
2. Con los tres modelos listos arranca el motor y empieza a escuchar. Habla con naturalidad: cuando haces una pausa, tu frase se transcribe y se envía como prompt.
3. Cuando Claude termina, llama a su herramienta `say` con un resumen hablado y lo oyes. El texto del chat queda limpio.
4. Si hablas mientras suena la voz, se corta el audio, se aborta el turno de Claude y se procesa tu frase completa.
5. `/voz off` apaga todo y libera el micrófono.

Mientras la voz está activa siempre ves si el micrófono está abierto:

- línea de estado: `Voz: escuchando`, `transcribiendo`, `hablando`, `descargando stt 42%`;
- una banda sobre el prompt con `● Micro abierto · <estado>`;
- el panel **Voz** (en terminales de 110 columnas o más) con el estado, una barra con el nivel del micrófono, la última frase transcrita y el progreso de las descargas.

### Sensibilidad del micrófono

El panel tiene una barra de nivel con botones `-` y `+` para ajustar el umbral, como el nivel de activación de voz de TeamSpeak. Lo que suene por debajo del umbral cuenta como silencio. Súbelo si el ruido o el eco activan la escucha y bájalo si no te detecta. Se aplica en vivo y se guarda: al volver a activar `/voz` parte del último valor (0.05 la primera vez).

### Pausa antes de responder

Cuando dejas de hablar, el motor espera 500 ms de silencio antes de dar tu frase por terminada y enviarla. Si te corta a mitad de frase cuando haces pausas, súbelo con los botones `-` y `+` de "pausa" en el panel (de 100 en 100 ms, entre 100 y 5000), o al activar con `/voz --silence 800`. Se aplica en vivo y se guarda igual que el umbral. Con valores altos la respuesta tarda más en empezar.

### Rutas propias de modelos

```text
/voz --stt /ruta/parakeet --tts /ruta/supertonic --vad /ruta/silero_vad.onnx
```

Las rutas no pueden llevar espacios. También sirven las variables `CLAUDE_VOICE_STT_DIR`, `CLAUDE_VOICE_TTS_DIR` y `CLAUDE_VOICE_VAD_MODEL`.

## Modelos

| Modelo | Para qué | Descarga | Origen |
|---|---|---|---|
| NVIDIA Parakeet TDT 0.6b v3 (int8) | Voz a texto, multilingüe | ~465 MB | [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx/releases/tag/asr-models) |
| Supertonic 3 int8 (voz M1) | Texto a voz, español | ~123 MB | [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx/releases/tag/tts-models) |
| Silero VAD | Detectar cuándo hablas | ~0.6 MB | [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx/releases/tag/asr-models) |

Se guardan en `${XDG_DATA_HOME:-~/.local/share}/claude-voice/models`. Revisa la licencia de cada modelo antes de redistribuirlos: este repositorio no los incluye.

También puedes manejarlos desde la línea de comandos:

```bash
claude-voice-engine models status          # qué hay y dónde
claude-voice-engine models download stt    # stt, tts o vad
```

## Cómo funciona

```text
micrófono ─► parec ─► [umbral] ─► Silero VAD ─► Parakeet ─► evento "user"
                                                                 │
        Claude Code  ◄── $.prompt.submit ◄───────────────────────┘  (plugin)
             │
             └─► herramienta say ─► engine send speak ─► Supertonic ─► pacat ─► altavoces
```

- El mod arranca `claude-voice-engine serve` y lee sus eventos (una línea JSON por línea). Le da órdenes con `claude-voice-engine send '<json>'` a través de un socket Unix.
- Mientras la voz está activa, el mod agrega al prompt de sistema la instrucción de llamar a `say` al final de cada respuesta. `say` es una herramienta del propio mod, así que no pasa por Bash ni por un servidor MCP, y no pide permiso en cada turno.
- Barge-in: el motor corta su audio y avisa; el mod aborta el turno con `$.turn.abort` y envía tu frase.
- El eco se reduce con el módulo `module-echo-cancel` de PipeWire, que el motor carga al empezar y descarga al terminar.

El contrato completo está en [PROTOCOL.md](PROTOCOL.md).

## Privacidad

- El micrófono está abierto mientras `/voz` está activo. Lo que transcribes se envía a Claude como cualquier otro prompt.
- El audio no sale de tu máquina. Lo único que usa la red son las descargas de modelos que tú confirmas y el uso normal de Claude Code.
- El motor no filtra qué audio ambiente envía: cualquier cosa que el VAD tome como voz y supere el umbral se transcribe y se manda. Apaga `/voz` si hay otras conversaciones cerca.

## Problemas frecuentes

| Síntoma | Qué hacer |
|---|---|
| "No encuentro el motor" | Instala el motor (paso 1) o apunta `CLAUDE_VOICE_ENGINE` al binario. El mod busca en `PATH`, en `~/.cargo/bin` y en `~/.local/bin`. |
| `/voz` no existe | Los mods no están activos: acepta el aviso de Claude Code o arranca con `--plugin-dir`. |
| El bot se corta solo | El micrófono oye los altavoces. Usa audífonos o sube el umbral en el panel. |
| Claude no habla | Avisa con un toast si no llamó a `say`. Es una instrucción de prompt, así que a veces la omite: vuelve a pedirlo. |
| Falta un modelo | Pulsa "Descargar lo que falta" en el panel o usa `models download`. |

## Límites conocidos

- Solo Linux y solo español (la voz y la instrucción de resumen).
- Una sesión de voz por proceso de Claude Code.
- Mientras se transcribe una frase, el bucle del motor espera: una frase muy larga dicha justo después de otra puede perder el principio.
- Las rutas de `--stt`, `--tts` y `--vad` no admiten espacios.
- Los permisos de herramientas de Claude Code se siguen aprobando con el teclado.
- Si dos motores corren a la vez, el que termine primero descarga el módulo de eco del otro.

## Desarrollo

```bash
cd engine
cargo test                                   # pruebas unitarias
cargo build --release

# Prueba sin micrófono ni altavoces, con un audio de 16 kHz mono
./target/release/claude-voice-engine serve --socket /tmp/cv.sock \
  --input-wav tests/fixtures/hola_lead.wav --no-audio-out --exit-after-input

cd ..
claude plugin validate plugin
claude plugin test plugin
```

El audio de prueba necesita un poco de silencio al inicio, como un micrófono real: el VAD no detecta una frase que empieza en la primera muestra.

## Releases

Se hacen a mano desde tu máquina, sin CI. La versión vive en `engine/Cargo.toml` y `plugin/.claude-plugin/plugin.json`, y las notas salen de `CHANGELOG.md`.

1. Agrega una sección `## X.Y.Z` al principio de `CHANGELOG.md` y haz commit.
2. `scripts/release.sh X.Y.Z` sube la versión, compila el motor, corre los tests, empaqueta `dist/claude-voice-engine-vX.Y.Z-linux-x86_64.tar.gz` con su `.sha256`, hace el commit `chore: release vX.Y.Z` y crea el tag. No sube nada.
3. Revisa `dist/` y publica con `scripts/release.sh X.Y.Z --publish`, o a mano: `git push origin HEAD vX.Y.Z && gh release create vX.Y.Z dist/*.tar.gz dist/*.sha256 --title vX.Y.Z --notes-file dist/notes.md`.

El binario es para Linux x86_64 con glibc, compilado en la máquina que corre el script. Para otras plataformas, `cargo install` desde el repo.

## Agradecimientos

[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) (motor de inferencia), NVIDIA Parakeet, [Supertonic](https://github.com/supertone-inc/supertonic) y [Silero VAD](https://github.com/snakers4/silero-vad).

## Licencia

MIT. Ver [LICENSE](LICENSE).
