# Engine protocol

The plugin (TypeScript mod) talks to `claude-voice-engine` (Rust). All engine output is one JSON object per line.

## `models status [--json]`
One line:
`{"type":"models","data_dir":"<path>","items":[{"id":"stt"|"tts"|"vad","name":"Parakeet TDT 0.6b v3 int8","path":"<path>"|null,"found":true,"size_mb":650,"url":"<download url>","source":"plugin"|"custom"|null}]}`

`size_mb` is always a number (MiB, 1 decimal): the on-disk size when `found`, the download size when not.

Search order per model: `--stt/--tts/--vad` or env `CLAUDE_VOICE_STT_DIR` / `CLAUDE_VOICE_TTS_DIR` / `CLAUDE_VOICE_VAD_MODEL` (source `custom`), then `<data_dir>` (source `plugin`, `data_dir` = `$XDG_DATA_HOME` or `~/.local/share`, plus `/claude-voice/models`).
Layout: stt = dir with encoder.int8.onnx, decoder.int8.onnx, joiner.int8.onnx, tokens.txt. tts = dir with duration_predictor, text_encoder, vector_estimator, vocoder (each `.onnx` or `.int8.onnx`), tts.json, unicode_indexer.bin, voice.bin. vad = silero_vad.onnx file.

## `models download <stt|tts|vad> [--dir DIR]`
Downloads into `DIR` (default `<data_dir>`), never without being called explicitly. Streams
`{"type":"download","id":"stt","pct":0-100,"mb_done":12.3,"mb_total":650.0,"mbps":8.1}` about once a second, then
`{"type":"download_done","id":"stt","path":"<path>"}`, or `{"type":"error","message":"..."}` and exit code 1.

## `serve --socket PATH [--stt DIR --tts DIR --vad FILE] [--threshold 0.05] [--silence 500] [--input-wav FILE [--exit-after-input]] [--no-audio-out]`
Loads the models, opens the mic (or reads `--input-wav` 16 kHz mono instead; with `--exit-after-input` it exits after the last phrase, else it keeps running for socket commands; the wav needs a little leading silence like a real mic, the VAD misses a phrase that starts at sample 0; `--no-audio-out` synthesizes without playing), and prints:
- `{"type":"state","state":"loading"|"listening"|"transcribing"|"speaking"|"stopped"}`
- `{"type":"ready"}` once the models are loaded
- `{"type":"level","v":0.0-1.0}` (about 15 per second, the level before the gate)
- `{"type":"user","text":"..."}` a transcribed phrase
- `{"type":"barge_in"}` the user spoke over the engine's own speech; playback is already stopped
- `{"type":"echo_dropped","why":"window"|"text","text"?}` a phrase was discarded as the engine's own echo: it began while the engine spoke or within 1.2 s after (`window`), or its words match what was just said (`text`, with the transcript)
- `{"type":"speech_done"}` the queued speech finished playing
- `{"type":"error","message":"..."}`
End of phrase: `--silence MS` (default 500, clamped to 100..5000) is the quiet time after which the VAD closes a phrase. Voice gate: below `threshold` (same 0..1 scale as `level`) the audio counts as silence, with a 320 ms hold. Echo cancel through PipeWire `module-echo-cancel` when it loads. While speaking, 8 consecutive speech chunks, or a phrase the VAD closes, stop playback and emit `barge_in` (no VAD reset, the phrase is kept and emitted as `user`).

Commands arrive on the unix socket `PATH`, one JSON line per connection, answered with one line `{"ok":true}` or `{"ok":false,"error":"..."}`:
- `{"cmd":"speak","text":"..."}` queues text (split by sentence, synthesized and played in order, state `speaking`, `speech_done` at the end). Returns at once.
- `{"cmd":"stop_speech"}`
- `{"cmd":"set_threshold","v":0.1}`
- `{"cmd":"set_silence","v":800}` end-of-phrase quiet time in ms (rebuilds the VAD, a phrase in progress is dropped)
- `{"cmd":"shutdown"}` stops, frees mic and echo-cancel module, exits 0.

## `send '<json>' [--socket PATH]`
Connects to the socket, writes the JSON line, prints the reply line, exit 0 when `ok` is true. `PATH` defaults to env `CLAUDE_VOICE_SOCKET`.
