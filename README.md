# RecorderCtrl for Linux phones

[![Tests](https://github.com/VoidedKN0X/RecorderCtrl-Linux/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/VoidedKN0X/RecorderCtrl-Linux/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/VoidedKN0X/RecorderCtrl-Linux?label=release)](https://github.com/VoidedKN0X/RecorderCtrl-Linux/releases/latest) [![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

**A private, offline voice recorder with speech to text on the phone, for postmarketOS / Phosh.**

The Linux port of [RecorderCtrl](https://github.com/VoidedKN0X/RecorderCtrl) for Android: the same app,
written natively in Rust with GTK 4, libadwaita and GStreamer (no emulation, no web view). It records
voice notes, talks and music with a live level meter, keeps going with the screen off, keeps every
recording in its own private storage until you share it or save a copy, and turns recordings into text
with [whisper.cpp](https://github.com/ggml-org/whisper.cpp), built into the app. It never goes online.

Part of the Ctrl series by VKNXWorks.

## Screenshots

<p><img src="data/screenshots/1-record.png" width="200" alt="Record"> <img src="data/screenshots/2-recordings.png" width="200" alt="Your recordings"> <img src="data/screenshots/3-trim.png" width="200" alt="Trim or cut a recording"></p>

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
  not its name, unless you turn on **Name in the media controls** in Settings, which is only offered
  while the app lock is off): play or pause, 10 seconds back or forward
- **Trim and cut:** keep only a part of a recording, or remove a part, without re-encoding; the result is
  saved as a new recording next to the original, with the bookmarks moved along
- **Speech to text on the phone** with whisper.cpp 1.9.5: transcribe a recording in the background with
  progress and Cancel (also in the notification), in the language you pick or detected automatically. The
  transcript shows every line with its time (tap one to play from there; the line being played is
  highlighted and followed), is searchable from the Recordings tab, and exports as .txt or .srt. The pencil
  lets you **correct the text**: tap a line to listen to it, change it, or empty it to remove it. You import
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
- **Ctrl Tonal look**, as in RecorderCtrl for Android: every screen built from deep tones of one
  colour family (soft light ones in light mode), worked out from the phone's accent colour ("Colour from
  wallpaper", on by default) or RecorderCtrl's own mint; settings lists as solid rounded blocks with icons
  in small tiles, accent switches with a white knob and a light tick, the recording time inside the
  glowing Pulse ring, and the floating pill tab bar (see-through over a blur of what scrolls under it, or solid with nothing
  blurred with Reduce transparency).
  Dark and light follow Phosh's dark-style setting or your choice (System, Light, Dark, Black: Black
  keeps a true-black background). System fonts only; the app icon is the Android one
- **Short vibrations** when you switch tabs, flip a switch or type your PIN; a firmer one after a wrong PIN. They follow the phone's own feedback setting (feedbackd): on silent nothing vibrates. The app has no switch of its own for them.
- A hidden easter egg

## Install

**With apk (recommended).** Add the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk) to the phone once (three commands, in its README), then:

```sh
sudo apk add recorderctrl
```

It installs in `/usr` with everything it needs, and updates with the rest of the system (`sudo apk upgrade`, or GNOME Software's updates).

**Or by hand, from a release:**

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

## Built by GitHub

**Built by GitHub, not on a personal computer.** Releases are built by [GitHub Actions](.github/workflows/ci.yml)
from the code in this repository, natively on aarch64 in Alpine edge, after the tests pass; the job that
builds has no secrets and the job that publishes runs none of the app's code.

**Check a download.** Compare `sha256sum RecorderCtrl-Linux-<version>-aarch64-alpine.tar.gz` with the SHA-256 in
the release notes, and check where it was built with the [GitHub CLI](https://cli.github.com/):
`gh attestation verify RecorderCtrl-Linux-<version>-aarch64-alpine.tar.gz -R VoidedKN0X/RecorderCtrl-Linux --signer-workflow VoidedKN0X/ctrl-apk/.github/workflows/app-release.yml`
(the release workflow is shared by all Ctrl apps and lives in the Ctrl apk repository).

## Privacy

RecorderCtrl has no server of its own and no analytics. It only talks to the servers and services you set up or that the app is for, and sends your data, sign-ins and keys nowhere else.

## Security

Found a security problem? Please don't open a public issue: [report it privately](https://github.com/VoidedKN0X/RecorderCtrl-Linux/security/advisories/new). [SECURITY.md](SECURITY.md) says what counts, which versions get fixes and how releases are built and protected.

## What can't exist on Phosh

**Hide in screenshots** and **Hide in recent apps**: Wayland compositors give apps no way to keep their
window out of screenshots or the app switcher, so those two switches are left out. **Android's share
sheet** doesn't exist: Share opens the "Open with" app chooser with a copy named after the recording, and
"Share the text" of a transcript copies it to the clipboard. **The phone's screen lock for "Forgot PIN?"**:
there is no API for apps to ask for it, so the system asks for your phone's password instead. **Unrestricted battery use**
for "Transcribe while charging" is an Android setting; on Linux RecorderCtrl simply keeps running in the
background while the setting is on (and starts at login for it). **Pausing for internet calls in other
apps**: only calls in the Calls app (phone and SIP) and ModemManager can be seen. **Apps asking Android for
a voice recording** map to `recorderctrl --record-for FILE`. **The Android app's microphone processing
modes** map to PipeWire's echo-cancel source and a filter, as above. **Per-app language** is an Android
setting; RecorderCtrl follows the phone's language. **The app icon** is the Android one on its coral tile; Phosh has no themed
(monochrome) icons. **"Colour from wallpaper"** uses the accent colour chosen in the phone's settings
(libadwaita's), the closest thing Phosh has to Android's wallpaper colours.

## Development

Building from source and testing: [DEVELOPMENT.md](DEVELOPMENT.md).

## Support the project

RecorderCtrl is free and open source. If it's useful to you, you can support development on [GitHub Sponsors](https://github.com/sponsors/VoidedKN0X). Bugs and ideas are welcome in the [issue tracker](https://github.com/VoidedKN0X/RecorderCtrl-Linux/issues). Starring the repo helps too.

## The Ctrl series

Native apps for self-hosted services and everyday tools, all with the same design. Most of them exist for Android and for Linux phones (postmarketOS / Phosh). The Android apps install from their Releases page or the [CtrlF-Droid](https://github.com/VoidedKN0X/CtrlF-Droid) F-Droid repo, the Linux apps with apk from the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk).

| App | What it's for | Android | Linux |
| --- | --- | --- | --- |
| AdCtrl | Control your AdGuard Home DNS server | [AdCtrl](https://github.com/VoidedKN0X/AdCtrl) | [AdCtrl-Linux](https://github.com/VoidedKN0X/AdCtrl-Linux) |
| ArrCtrl | Radarr, Sonarr, Prowlarr, Bazarr, qBittorrent, autobrr and Cleanuparr in one app | [ArrCtrl](https://github.com/VoidedKN0X/ArrCtrl) | [ArrCtrl-Linux](https://github.com/VoidedKN0X/ArrCtrl-Linux) |
| AskCtrl | Chat with Claude, OpenAI and your own AI servers, with your own keys | [AskCtrl](https://github.com/VoidedKN0X/AskCtrl) | [AskCtrl-Linux](https://github.com/VoidedKN0X/AskCtrl-Linux) |
| AuthCtrl | Offline two-factor authenticator with an encrypted vault | [AuthCtrl](https://github.com/VoidedKN0X/AuthCtrl) | [AuthCtrl-Linux](https://github.com/VoidedKN0X/AuthCtrl-Linux) |
| BeamCtrl | TV remote for phones with an IR blaster | [BeamCtrl](https://github.com/VoidedKN0X/BeamCtrl) | – |
| BinCtrl | Waste collection calendar for Belgium, with reminders | [BinCtrl](https://github.com/VoidedKN0X/BinCtrl) | [BinCtrl-Linux](https://github.com/VoidedKN0X/BinCtrl-Linux) |
| CallCtrl | Phone app: dialer, call history and in-call screen | [CallCtrl](https://github.com/VoidedKN0X/CallCtrl) | – |
| CameraCtrl | Private camera with RAW (DNG) on every lens | [CameraCtrl](https://github.com/VoidedKN0X/CameraCtrl) | [CameraCtrl-Linux](https://github.com/VoidedKN0X/CameraCtrl-Linux) |
| ChatCtrl | Matrix chat client for matrix.org and self-hosted Synapse | [ChatCtrl](https://github.com/VoidedKN0X/ChatCtrl) | [ChatCtrl-Linux](https://github.com/VoidedKN0X/ChatCtrl-Linux) |
| ClockCtrl | Alarms, timers, stopwatch and world clock | [ClockCtrl](https://github.com/VoidedKN0X/ClockCtrl) | [ClockCtrl-Linux](https://github.com/VoidedKN0X/ClockCtrl-Linux) |
| ContactCtrl | Contacts: browse, edit, import and export | [ContactCtrl](https://github.com/VoidedKN0X/ContactCtrl) | – |
| CordCtrl | Unofficial, native Discord client | [CordCtrl](https://github.com/VoidedKN0X/CordCtrl) | [CordCtrl-Linux](https://github.com/VoidedKN0X/CordCtrl-Linux) |
| CraftyCtrl | Manage Minecraft servers on Crafty Controller | [CraftyCtrl](https://github.com/VoidedKN0X/CraftyCtrl) | [CraftyCtrl-Linux](https://github.com/VoidedKN0X/CraftyCtrl-Linux) |
| DateCtrl | Calendar for the calendars on your phone and your accounts | [DateCtrl](https://github.com/VoidedKN0X/DateCtrl) | [DateCtrl-Linux](https://github.com/VoidedKN0X/DateCtrl-Linux) |
| DiagCtrl | Offline phone tests and reports | [DiagCtrl](https://github.com/VoidedKN0X/DiagCtrl) | – |
| DocCtrl | Private, offline viewer for PDFs, e-books and comics | [DocCtrl](https://github.com/VoidedKN0X/DocCtrl) | [DocCtrl-Linux](https://github.com/VoidedKN0X/DocCtrl-Linux) |
| FilesCtrl | File manager with NFS, SMB, SFTP, FTP and WebDAV | [FilesCtrl](https://github.com/VoidedKN0X/FilesCtrl) | [FilesCtrl-Linux](https://github.com/VoidedKN0X/FilesCtrl-Linux) |
| FluxCtrl | Native Fluxer chat client with voice and video calls | [FluxCtrl](https://github.com/VoidedKN0X/FluxCtrl) | [FluxCtrl-Linux](https://github.com/VoidedKN0X/FluxCtrl-Linux) |
| FrigateCtrl | Watch and review your Frigate NVR cameras | [FrigateCtrl](https://github.com/VoidedKN0X/FrigateCtrl) | [FrigateCtrl-Linux](https://github.com/VoidedKN0X/FrigateCtrl-Linux) |
| GalleryCtrl | Private, offline gallery with an encrypted vault | [GalleryCtrl](https://github.com/VoidedKN0X/GalleryCtrl) | [GalleryCtrl-Linux](https://github.com/VoidedKN0X/GalleryCtrl-Linux) |
| HomeCtrl | Native app for your Home Assistant | [HomeCtrl](https://github.com/VoidedKN0X/HomeCtrl) | [HomeCtrl-Linux](https://github.com/VoidedKN0X/HomeCtrl-Linux) |
| ImmichCtrl | Photos and backup for your Immich server | [ImmichCtrl](https://github.com/VoidedKN0X/ImmichCtrl) | [ImmichCtrl-Linux](https://github.com/VoidedKN0X/ImmichCtrl-Linux) |
| JellyCtrl | Movies, shows, music and Live TV from Jellyfin | [JellyCtrl](https://github.com/VoidedKN0X/JellyCtrl) | [JellyCtrl-Linux](https://github.com/VoidedKN0X/JellyCtrl-Linux) |
| LijnCtrl | Live De Lijn bus and tram departures | [LijnCtrl](https://github.com/VoidedKN0X/LijnCtrl) | [LijnCtrl-Linux](https://github.com/VoidedKN0X/LijnCtrl-Linux) |
| LinkCtrl | Connect your phone and computer (KDE Connect) | [LinkCtrl](https://github.com/VoidedKN0X/LinkCtrl) | [LinkCtrl-Linux](https://github.com/VoidedKN0X/LinkCtrl-Linux) |
| LumenCtrl | Private, offline photo and video editor | [LumenCtrl](https://github.com/VoidedKN0X/LumenCtrl) | [LumenCtrl-Linux](https://github.com/VoidedKN0X/LumenCtrl-Linux) |
| MailCtrl | Email for Gmail and Proton Mail | [MailCtrl](https://github.com/VoidedKN0X/MailCtrl) | [MailCtrl-Linux](https://github.com/VoidedKN0X/MailCtrl-Linux) |
| MapsCtrl | Private, offline maps and navigation | [MapsCtrl](https://github.com/VoidedKN0X/MapsCtrl) | [MapsCtrl-Linux](https://github.com/VoidedKN0X/MapsCtrl-Linux) |
| MemoCtrl | Notes on your Memos server | [MemoCtrl](https://github.com/VoidedKN0X/MemoCtrl) | [MemoCtrl-Linux](https://github.com/VoidedKN0X/MemoCtrl-Linux) |
| NaviCtrl | Music player for Navidrome servers | [NaviCtrl](https://github.com/VoidedKN0X/NaviCtrl) | [NaviCtrl-Linux](https://github.com/VoidedKN0X/NaviCtrl-Linux) |
| NtfyCtrl | Shared ntfy push service for the Ctrl apps, with topics and history | – | [NtfyCtrl-Linux](https://github.com/VoidedKN0X/NtfyCtrl-Linux) |
| PaperCtrl | Scan and browse documents on Paperless-ngx | [PaperCtrl](https://github.com/VoidedKN0X/PaperCtrl) | [PaperCtrl-Linux](https://github.com/VoidedKN0X/PaperCtrl-Linux) |
| PrintCtrl | Bambu Lab printers through Bambuddy, and Spoolman spools | [PrintCtrl](https://github.com/VoidedKN0X/PrintCtrl) | [PrintCtrl-Linux](https://github.com/VoidedKN0X/PrintCtrl-Linux) |
| ProxCtrl | Manage your Proxmox VE server | [ProxCtrl](https://github.com/VoidedKN0X/ProxCtrl) | [ProxCtrl-Linux](https://github.com/VoidedKN0X/ProxCtrl-Linux) |
| **RecorderCtrl** (this app) | Private, offline voice recorder | [RecorderCtrl](https://github.com/VoidedKN0X/RecorderCtrl) | [RecorderCtrl-Linux](https://github.com/VoidedKN0X/RecorderCtrl-Linux) |
| ReelCtrl | Video and music player for the files on your phone and network streams | [ReelCtrl](https://github.com/VoidedKN0X/ReelCtrl) | [ReelCtrl-Linux](https://github.com/VoidedKN0X/ReelCtrl-Linux) |
| RideCtrl | Offline maintenance, fuel and mod log for your vehicles | [RideCtrl](https://github.com/VoidedKN0X/RideCtrl) | [RideCtrl-Linux](https://github.com/VoidedKN0X/RideCtrl-Linux) |
| SeerrCtrl | Request movies and shows on Seerr / Jellyseerr | [SeerrCtrl](https://github.com/VoidedKN0X/SeerrCtrl) | [SeerrCtrl-Linux](https://github.com/VoidedKN0X/SeerrCtrl-Linux) |
| SendCtrl | Send files and text to nearby devices with LocalSend | [SendCtrl](https://github.com/VoidedKN0X/SendCtrl) | [SendCtrl-Linux](https://github.com/VoidedKN0X/SendCtrl-Linux) |
| ShutterCtrl | Remote control and photo transfer for Canon cameras | [ShutterCtrl](https://github.com/VoidedKN0X/ShutterCtrl) | – |
| SkyCtrl | Weather, air quality, pollen and warnings for your places | [SkyCtrl](https://github.com/VoidedKN0X/SkyCtrl) | [SkyCtrl-Linux](https://github.com/VoidedKN0X/SkyCtrl-Linux) |
| SoundCtrl | JBL headphones and speakers, without the account | [SoundCtrl](https://github.com/VoidedKN0X/SoundCtrl) | – |
| SumCtrl | Offline calculator, unit converter and work tools | [SumCtrl](https://github.com/VoidedKN0X/SumCtrl) | [SumCtrl-Linux](https://github.com/VoidedKN0X/SumCtrl-Linux) |
| SynapseCtrl | Administer your Matrix Synapse server | [SynapseCtrl](https://github.com/VoidedKN0X/SynapseCtrl) | [SynapseCtrl-Linux](https://github.com/VoidedKN0X/SynapseCtrl-Linux) |
| TalkCtrl | Cardo intercom settings, radio and updates | [TalkCtrl](https://github.com/VoidedKN0X/TalkCtrl) | – |
| TapoCtrl | Tapo plugs, bulbs and cameras on your home network | [TapoCtrl](https://github.com/VoidedKN0X/TapoCtrl) | [TapoCtrl-Linux](https://github.com/VoidedKN0X/TapoCtrl-Linux) |
| TextCtrl | Private SMS and MMS messaging | [TextCtrl](https://github.com/VoidedKN0X/TextCtrl) | – |
| TrueCtrl | Monitor and manage your TrueNAS server | [TrueCtrl](https://github.com/VoidedKN0X/TrueCtrl) | [TrueCtrl-Linux](https://github.com/VoidedKN0X/TrueCtrl-Linux) |
| TubeCtrl | YouTube without ads, with SponsorBlock, Return YouTube Dislike and DeArrow | [TubeCtrl](https://github.com/VoidedKN0X/TubeCtrl) | [TubeCtrl-Linux](https://github.com/VoidedKN0X/TubeCtrl-Linux) |
| VaultCtrl | Bitwarden and Vaultwarden password manager | [VaultCtrl](https://github.com/VoidedKN0X/VaultCtrl) | [VaultCtrl-Linux](https://github.com/VoidedKN0X/VaultCtrl-Linux) |
| WakeCtrl | Keep the screen awake, per app or while charging | [WakeCtrl](https://github.com/VoidedKN0X/WakeCtrl) | – |
| WrtCtrl | Manage your OpenWrt router | [WrtCtrl](https://github.com/VoidedKN0X/WrtCtrl) | [WrtCtrl-Linux](https://github.com/VoidedKN0X/WrtCtrl-Linux) |

## License

GPL-3.0, like RecorderCtrl. whisper.cpp and ggml are © The ggml authors, under the MIT licence
([whisper.cpp/LICENSE](whisper.cpp/LICENSE)); the app shows it under **Open-source parts** on the You page.
