#!/bin/sh
# Build RecorderCtrl for the phone here, then install it into the phone user's ~/.local
# (no root needed): binary, app-grid entry and icon.
#   PHONE=user@172.16.42.1 scripts/install-phone.sh
set -eu
cd "$(dirname "$0")/.."
PHONE="${PHONE:-user@172.16.42.1}"
SSH_OPTS="${SSH_OPTS:-}"
PROFILE="${PROFILE:-release}"
sh scripts/build-phone.sh --profile "$PROFILE"
tar -cf - -C target/aarch64-unknown-linux-musl/"$PROFILE" recorderctrl -C "$PWD/data" com.vknxworks.RecorderCtrl.desktop -C "$PWD/data/icons" com.vknxworks.RecorderCtrl.png |
ssh $SSH_OPTS "$PHONE" 'set -e
  d=$(mktemp -d); tar -xf - -C "$d"
  mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
  install -m 755 "$d/recorderctrl" ~/.local/bin/recorderctrl
  sed "s#^Exec=recorderctrl#Exec=$HOME/.local/bin/recorderctrl#" "$d/com.vknxworks.RecorderCtrl.desktop" > ~/.local/share/applications/com.vknxworks.RecorderCtrl.desktop
  install -m 644 "$d/com.vknxworks.RecorderCtrl.png" ~/.local/share/icons/hicolor/256x256/apps/
  # A running instance (recording in the background, Transcribe while charging) keeps the old binary.
  pkill -x recorderctrl 2>/dev/null || true
  rm -rf "$d"
  gtk4-update-icon-cache -q -t -f ~/.local/share/icons/hicolor 2>/dev/null || true
  update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
  echo "installed: ~/.local/bin/recorderctrl"'
