# RecorderCtrl for Linux phones

**A private, offline voice recorder with speech to text on the phone, for postmarketOS / Phosh.**

The Linux port of [RecorderCtrl](https://github.com/VoidedKN0X/RecorderCtrl) for Android: the same app,
written natively in Rust with GTK 4, libadwaita and GStreamer (no emulation, no web view). It records
voice notes, talks and music with a live level meter, keeps going with the screen off, keeps every
recording in its own private storage until you share it or save a copy, and turns recordings into text
with [whisper.cpp](https://github.com/ggml-org/whisper.cpp), built into the app. It never goes online.

Part of the Ctrl series by VKNXWorks.

## Features

- **Works fully offline.** RecorderCtrl has no network code at all and never connects to anything
- **Recording** with a timer inside a ring that goes round once a minute, a live level meter, Pause and
  Resume, Stop and save, and Discard. It keeps going with the window closed or the screen off (the phone
  doesn't suspend while it records), with Pause, Add bookmark and Stop and save in the notification
- **Bookmarks while recording:** mark a moment with one tap (on the Record screen or in the notification);
  the recording's player lists them to jump straight there
- **Pauses during calls:** while the phone rings or a call is going on in the Calls app (phone calls and
  SIP internet calls) or through ModemManager, the recording pauses, and carries on after it (can be
  switched off)
- **Quality:** Standard and High (AAC .m4a), Small (Opus .ogg) or **Lossless** (16-bit WAV), mono or
  stereo, and the microphone tuned for normal sound, voice (PipeWire's echo-cancelling source when the
  phone has one, otherwise a filter against rumble and wind) or unprocessed for music (straight from the
  hardware microphone)
- **Microphone choice:** automatic, the phone's own, a wired or USB microphone, or a Bluetooth headset's
  microphone; if the one you chose isn't connected, RecorderCtrl says so and uses the phone's choice
- **Recordings:** a list with name, date, length and size, search through names and transcripts, and a
  player with seeking and 0.75× to 2× speed (without changing the pitch), with **playback controls in the
  notification** and on Phosh's lock screen and quick settings (MPRIS; it only says "Playing a recording",
  not its name): play or pause, 10 seconds back or forward
- **Trim and cut:** keep only a part of a recording, or remove a part, without re-encoding; the result is
  saved as a new recording next to the original, with the bookmarks moved along
- **Speech to text on the phone** with whisper.cpp 1.9.5: transcribe a recording in the background with
  progress and Cancel (also in the notification), in the language you pick or detected automatically. The
  transcript shows every line with its time (tap one to play from there; the line being played is
  highlighted and followed), is searchable from the Recordings tab, and exports as .txt or .srt. You import
  the model file yourself (RecorderCtrl never downloads anything); nothing is uploaded. Optionally
  **transcribe while charging**: recordings without a transcript are done by themselves, one at a time,
  while the phone charges; unplugging stops it and it carries on next time
- **Export and import** of RecorderCtrl's settings to a file you choose (no recordings, transcripts, model,
  PIN or privacy settings), in the same format as the Android app's
- **Private by default:** recordings live in `~/.local/share/recorderctrl`, readable only by you. The list
  of recordings and the transcripts are also encrypted by RecorderCtrl itself (AES-256-GCM, with a key kept
  in the keyring). Share one, or save a copy to `~/Recordings/RecorderCtrl`, when you want to
- **Recovers cut-off recordings** when the phone was switched off or the app was stopped while recording:
  .m4a recordings are written in fragments of a second, and WAV headers are repaired
- **Works with other programs:** `recorderctrl --record-for FILE` shows the Record screen, and the
  recording is written to FILE (or into FILE when it's a folder) for the program that asked, which gets its
  path on standard output (the stand-in for Android's "record audio" request)
- **App lock** with its own PIN (at least 6 digits, PBKDF2 with 600,000 rounds, wrong-PIN waits) and
  optional fingerprint unlock through fprintd; lock again as soon as you leave, after 1, 5 or 15 minutes or
  1 hour away, or only when the app restarts. "Forgot PIN?" resets RecorderCtrl and deletes the recordings
  kept in it. A running recording keeps going while the app is locked
- **English, Dutch, French and German**, following the phone's language
- **Ctrl Tonal look**, as in RecorderCtrl 0.13 for Android: every screen built from deep tones of one
  colour family (soft light ones in light mode), worked out from the phone's accent colour ("Colour from
  wallpaper", on by default) or RecorderCtrl's own mint; settings lists as solid rounded blocks with icons
  in small tiles, accent switches with a white knob and a light tick, the recording time inside the
  glowing Pulse ring, and the floating pill tab bar (see-through over a blur of what scrolls under it, or solid with nothing
  blurred with Reduce transparency).
  Dark and light follow Phosh's dark-style setting or your choice (System, Light, Dark, Black: Black
  keeps a true-black background). System fonts only; the app icon is the Android one
- A hidden easter egg

## Install

On the phone (postmarketOS / Alpine edge, aarch64), the packages it uses (most come with Phosh):

```sh
sudo apk add gtk4.0 libadwaita gnome-keyring libstdc++ gst-plugins-base gst-plugins-good \
    gst-plugins-bad gst-plugins-ugly gst-libav gst-plugin-pipewire
```

Then download `RecorderCtrl-Linux-<version>-aarch64-alpine.tar.gz` from the releases, and:

```sh
tar -xzf RecorderCtrl-Linux-*-aarch64-alpine.tar.gz
cd RecorderCtrl-Linux-*-aarch64-alpine
sh install.sh
```

It installs into `~/.local` (no root). Open RecorderCtrl from the app grid.

**Speech to text:** download a whisper.cpp model such as `ggml-base.bin` (Settings > Speech to text >
**Where do I get a model?** opens the page), import it under **Import a model**, then open a recording and
tap **Transcribe**. Bigger models (`ggml-small.bin`, `ggml-medium.bin`) are more accurate but slower and need
more memory; quantised ones (`q5_1`, `q8_0`) are smaller and faster. It needs a 64-bit ARM processor with
ARMv8.2 dot product (most phones from 2018 on).

## Build

On a PC, cross-compiled for the phone (nothing is built on the phone):

```sh
scripts/make-sysroot.sh                          # once: the phone's libraries (Alpine aarch64)
scripts/build-phone.sh --release                 # cross-build for the phone (whisper.cpp included)
scripts/make-release.sh                          # the release tarball
PHONE=user@172.16.42.1 scripts/install-phone.sh  # build and install into the phone's ~/.local
RECORDERCTRL_DATA=/tmp/rc-test cargo run         # run on this computer with test data (no speech to text off ARM)
cargo test                                       # the unit tests (they record a test tone, never the microphone)
python3 -I scripts/i18n.py table . <android-res> # the translation tables from the Android app's strings
```

whisper.cpp 1.9.5 (commit `d1be6fde`) is in `whisper.cpp/`, trimmed to what the CPU build needs, and is
built into the binary by `build.rs` for ARMv8.2-A with half-precision maths and dot product.

For checking on a device: `RECORDERCTRL_TEST=1` runs a separate test instance (its own application id,
keyring item and media player name, so it never reaches a running RecorderCtrl; use it with
`RECORDERCTRL_DATA` pointing at a temporary folder), `RECORDERCTRL_TEST_SOURCE=sine` records a test tone instead of the microphone,
`RECORDERCTRL_TAB=recordings`, `RECORDERCTRL_PAGE=you|settings|transcript:N|edit:N`, and
`RECORDERCTRL_STEPS=rec-start@1,rec-pause@3,…` runs actions at those seconds. `RECORDERCTRL_TEST_FRAMES=12`
scrolls the visible list for 4 s after 12 s and prints the frame times (`CTRL_BLUR=0` turns the blur
behind the tab bar off, `CTRL_BLUR_RADIUS=<px>` changes its radius).

## Licence

GPL-3.0, like RecorderCtrl. whisper.cpp and ggml are © The ggml authors, under the MIT licence
([whisper.cpp/LICENSE](whisper.cpp/LICENSE)); the app shows it under **Open-source parts** on the You page.

## What can't exist on Phosh

**Hide in screenshots** and **Hide in recent apps**: Wayland compositors give apps no way to keep their
window out of screenshots or the app switcher, so those two switches are left out. **Android's share
sheet** doesn't exist: Share opens the "Open with" app chooser with a copy named after the recording, and
"Share the text" of a transcript copies it to the clipboard. **The phone's screen lock for "Forgot PIN?"**:
there is no API for apps to ask for it, so the reset is confirmed in the app. **Unrestricted battery use**
for "Transcribe while charging" is an Android setting; on Linux RecorderCtrl simply keeps running in the
background while the setting is on (and starts at login for it). **Pausing for internet calls in other
apps**: only calls in the Calls app (phone and SIP) and ModemManager can be seen. **Apps asking Android for
a voice recording** map to `recorderctrl --record-for FILE`. **The Android app's microphone processing
modes** map to PipeWire's echo-cancel source and a filter, as above. **Per-app language** is an Android
setting; RecorderCtrl follows the phone's language. **The app icon** is the Android one on its coral tile; Phosh has no themed
(monochrome) icons. **"Colour from wallpaper"** uses the accent colour chosen in the phone's settings
(libadwaita's), the closest thing Phosh has to Android's wallpaper colours.
