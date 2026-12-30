#!/usr/bin/env bash
# Voice off: Claude must not call `say`. Runs plugin/evals on your account (costs tokens).
set -euo pipefail
cd "$(dirname "$0")/.."
claude plugin eval ./plugin --ablation none --no-publish --trust-plugin --max-cost-usd 1 "$@"
