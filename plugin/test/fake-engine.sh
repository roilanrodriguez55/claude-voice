#!/usr/bin/env bash
# Imitates claude-voice-engine's protocol (see PROTOCOL.md) for tests.
case "$1" in
  models)
    if [ "$2" = status ]; then
      echo '{"type":"models","data_dir":"/tmp","items":[{"id":"stt","name":"STT","path":"/tmp/stt","found":true,"size_mb":650,"source":"custom"},{"id":"tts","name":"TTS","path":"/tmp/tts","found":true,"size_mb":100,"source":"custom"},{"id":"vad","name":"VAD","path":"/tmp/vad.onnx","found":true,"size_mb":2,"source":"custom"}]}'
    else
      echo "{\"type\":\"download\",\"id\":\"$3\",\"pct\":50,\"mb_done\":1,\"mb_total\":2,\"mbps\":1.0}"
      echo "{\"type\":\"download_done\",\"id\":\"$3\",\"path\":\"/tmp/$3\"}"
    fi ;;
  serve)
    echo '{"type":"state","state":"loading"}'
    echo '{"type":"ready"}'
    echo '{"type":"state","state":"listening"}'
    echo '{"type":"user","text":"hola"}'
    sleep 30 ;;
  send) echo '{"ok":true}' ;;
esac
