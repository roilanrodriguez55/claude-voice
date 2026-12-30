#!/usr/bin/env bash
# Local release: bump version, build the engine, pack it, commit and tag.
# Nothing leaves this machine unless you pass --publish.
#
#   scripts/release.sh            # release the version already in engine/Cargo.toml
#   scripts/release.sh 0.2.0      # bump to 0.2.0 first
#   scripts/release.sh 0.2.0 --publish   # also push the commit and tag, and create the GitHub release
set -euo pipefail
cd "$(dirname "$0")/.."

version=""
publish=0
for a in "$@"; do
  case "$a" in
    --publish) publish=1 ;;
    [0-9]*.[0-9]*.[0-9]*) version="$a" ;;
    *) echo "usage: $0 [X.Y.Z] [--publish]" >&2; exit 2 ;;
  esac
done

current=$(sed -n 's/^version = "\(.*\)"/\1/p' engine/Cargo.toml | head -1)
version=${version:-$current}
tag="v$version"

[ -z "$(git status --porcelain --untracked-files=no)" ] || { echo "tracked files have uncommitted changes" >&2; exit 1; }
git rev-parse "$tag" >/dev/null 2>&1 && { echo "tag $tag already exists" >&2; exit 1; }
grep -q "^## $version\b" CHANGELOG.md || { echo "add a '## $version' section to CHANGELOG.md first" >&2; exit 1; }

scripts/bench.sh # voice off must not call `say`; costs tokens

if [ "$version" != "$current" ]; then
  sed -i "0,/^version = \".*\"/s//version = \"$version\"/" engine/Cargo.toml
  sed -i "s/\"version\": \".*\"/\"version\": \"$version\"/" plugin/.claude-plugin/plugin.json
fi

(cd engine && cargo build --release --locked)
(cd engine && cargo test --release --locked)

out="dist/claude-voice-engine-$tag-linux-x86_64"
rm -rf dist && mkdir -p "$out"
cp engine/target/release/claude-voice-engine LICENSE README.md "$out/"
tar -C dist -czf "$out.tar.gz" "$(basename "$out")"
(cd dist && sha256sum "$(basename "$out").tar.gz" > "$(basename "$out").tar.gz.sha256")

# Release notes: the changelog section of this version.
awk -v h="## $version" 'index($0, h) == 1 {on=1; next} /^## / {on=0} on' CHANGELOG.md > dist/notes.md

if ! git diff --quiet; then
  git add engine/Cargo.toml engine/Cargo.lock plugin/.claude-plugin/plugin.json
  git commit -m "chore: release $tag"
fi
git tag "$tag" # lightweight: needs no git identity
echo "built dist/ and tagged $tag"

if [ "$publish" = 1 ]; then
  git push origin HEAD "$tag"
  gh release create "$tag" "$out.tar.gz" "$out.tar.gz.sha256" --title "$tag" --notes-file dist/notes.md
else
  echo "to publish: git push origin HEAD $tag && gh release create $tag dist/*.tar.gz dist/*.sha256 --title $tag --notes-file dist/notes.md"
fi
