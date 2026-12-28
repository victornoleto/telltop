#!/bin/sh
# Draws the pictures of the README again, after a change in the look. Needs Chrome or Chromium and the DejaVu fonts.
set -eu
cd "$(dirname "$0")/.."
chrome=$(command -v google-chrome || command -v chromium || command -v chromium-browser)
PICTURES=$(mktemp -d)
export PICTURES
trap 'rm -r "$PICTURES"' EXIT
cargo test --quiet pictures -- --ignored
for page in "$PICTURES"/*.html; do
    size=$(sed -n 's/.*<title>\([0-9,]*\)<.*/\1/p' "$page")
    "$chrome" --headless --hide-scrollbars --user-data-dir="$PICTURES/chrome" --default-background-color=00000000 \
        --force-device-scale-factor=1.5 --window-size="$size" --screenshot="docs/$(basename "$page" .html).png" \
        "file://$page" 2>/dev/null
done
