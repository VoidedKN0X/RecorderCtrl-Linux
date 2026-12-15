# RecorderCtrl for Linux phones: development

Notes for building and checking RecorderCtrl; the user-facing description is in README.md.

Test and debug hooks (`RECORDERCTRL_*` environment variables, `CTRL_BLUR*`, the frame-time
measurement and any test-only options) exist only in builds with the `testhooks` cargo feature,
which is off by default and never used by `scripts/build-phone.sh --release` or
`scripts/make-release.sh`. Build a test binary with
`scripts/build-phone.sh --release --features testhooks`.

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
behind the tab bar off, `CTRL_BLUR_RADIUS=<dp>` changes its radius).

### Long runs and large text (test builds)

`RECORDERCTRL_TEST_SOAK=5` goes back to the first screen and opens the next tab or screen every 5 s, round and
round (`RECORDERCTRL_TEST_SOAK_ONLY=a,b` only those steps; `blank` is a plain page to compare with), to watch
memory, threads and file descriptors over 10 minutes. `RECORDERCTRL_TEST_FONT=1.25` or `CTRL_FONT_SCALE=1.25`
scales text like the system's text size and prints `TEST overflow` lines for anything wider than the
window. `CTRL_TEST_RELEASE=1` reports whether closed screens are freed (release.rs; `=0` keeps their
handlers).

## Releases

Releases are built by GitHub Actions, not on the PC (`.github/workflows/ci.yml`): bump `version` in
`Cargo.toml`, write the release note as the commit message's body, push to main. The tests run first;
then `scripts/make-release.sh` builds the tarball natively on aarch64 in Alpine edge, and the release is
published with the tarball, its SHA-256 and a build attestation.
