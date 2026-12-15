#!/bin/sh
# Builds the phone release tarball: RecorderCtrl-Linux-<version>-aarch64-alpine.tar.gz
# (recorderctrl, icon, desktop entry, install.sh).
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
sh scripts/build-phone.sh --release
R=target/release-pkg/RecorderCtrl-Linux-$V-aarch64-alpine
rm -rf "$R"; mkdir -p "$R"
cp target/aarch64-unknown-linux-musl/release/recorderctrl "$R/"
cp data/com.vknxworks.RecorderCtrl.desktop data/com.vknxworks.RecorderCtrl.metainfo.xml data/icons/com.vknxworks.RecorderCtrl.png LICENSE "$R/"
cp whisper.cpp/LICENSE "$R/LICENSE-whisper.cpp"
cat > "$R/install.sh" <<'INST'
#!/bin/sh
# Installs RecorderCtrl for the current user (no root). Run on the phone:  sh install.sh
# Needs: gtk4.0 libadwaita gnome-keyring libstdc++ gstreamer with the base, good, bad and ugly
# plugins (+ gst-libav or fdk-aac for AAC) and the PipeWire plugin:
#   sudo apk add gtk4.0 libadwaita gnome-keyring libstdc++ gst-plugins-base gst-plugins-good gst-plugins-bad gst-plugins-ugly gst-libav gst-plugin-pipewire
set -eu
cd "$(dirname "$0")"
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
install -m 755 recorderctrl ~/.local/bin/
sed "s#^Exec=recorderctrl#Exec=$HOME/.local/bin/recorderctrl#" com.vknxworks.RecorderCtrl.desktop > ~/.local/share/applications/com.vknxworks.RecorderCtrl.desktop
install -m 644 com.vknxworks.RecorderCtrl.png ~/.local/share/icons/hicolor/256x256/apps/
pkill -x recorderctrl 2>/dev/null || true
echo "RecorderCtrl installed. Open it from the app grid."
INST
chmod +x "$R/install.sh"
tar -czf "$R.tar.gz" -C target/release-pkg "$(basename "$R")"
sha256sum "$R.tar.gz" | sed 's# .*/#  #' > "$R.tar.gz.sha256"
echo "$R.tar.gz"
