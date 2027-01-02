# Changelog

What changed in each release of RecorderCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/RecorderCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.RecorderCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.0.31 (2027-01-02)

**Fixed:** scrolling the list with a finger that began on the slider of an open recording no longer moves the slider. And the slider of a recording that isn't playing stays at the beginning; before, it could be moved without any effect.

**Improved:** With the phone on its side and the keyboard open, a long title takes one line instead of two, and the field you type in stays in sight in a few more cases.

**Under the hood:** the libraries for the connection to the keyring are up to date. A file that is being saved for the first time at the very moment it is read is no longer taken for a damaged one.

## v1.0.30 (2026-12-31)

**Fixed:** **The app could, rarely, close by itself while a window to choose or save a file closed (a fault in GTK).** It no longer does.

- When the phone's sound service isn't there, "Record" says that it couldn't record.

Tested on a PC with the phone's system: every setting changed and kept after ending the app, a recording cut and exported, the file opened; "Record" without a sound service. On a Fairphone 6: the update from 1.0.29 with a PIN, a wrong and the right PIN, and locking again.

## v1.0.29 (2026-12-31)

**Fixed:** **The panel "Export" of a transcript can be used with the phone on its side.** It was higher than the screen there, and its last rows ("Transcribe again", "Delete the transcript") stood below the edge with no way to them. Now its content scrolls; with the phone upright it looks as before. In very large text a message at the bottom no longer breaks a word where the whole word has room. After turning the phone back upright the window no longer stays wider than the screen because of a large number. Tested on a PC with the phone's system and a made-up sound: the pages at 360 pixels wide in German and French, in normal and larger text, and the panel also on its side and in very large text. On a Fairphone 6: the export panel in English and German, and the update from 1.0.28 with a PIN, a wrong and the right one, and the lock when the app is covered. Not tried: a real recording from the microphone.

## v1.0.28 (2026-12-30)

**"Forgot PIN?"** now asks this phone's keyring first. When the keyring was shut and its question was closed or not answered, the recordings and settings were deleted, and only then it turned out that the lock couldn't go. Now nothing is deleted until the keyring is open. (Found in tests on a PC with the phone's system.)

Tested on a PC with the phone's system and made-up data: "Forgot PIN?" refused at the phone's question, with the keyring's question closed, not answered for two minutes and answered after 25 seconds, and a PIN typed meanwhile, with the app's files compared before and after; the PIN page; the pages in a window 360 px wide, in normal and larger text, in German and French; the first pages left alone for 30 seconds. On a Fairphone 6: the update from 1.0.27 with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: the phone's own password prompt and fingerprint reader.

## v1.0.27 (2026-12-30)

**Very large text:** the hints in empty fields get smaller letters instead of being cut off, and a long German word in the settings breaks where it should.

**Screen readers:** the search field is read out with its name.

**German dates** are written with their dot ("29. Dez.").

Tested on a PC with the phone's system and a made-up sound: 11 pages and small windows, light and dark, in normal and in very large text, in English, German and French, upright and on its side; the keyring shut, refused, and opened later, with and without a PIN, with the recordings and their names there again, and with the newer keyring service oo7, new and moved over; the PIN page with a keyboard and by touch, "Forgot PIN?" refused and agreed to; 400 starts, half of them locked. On a Fairphone 6: the update from 1.0.26 with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: the phone's microphone, its own password prompt and fingerprint reader.

## v1.0.26 (2026-12-30)

**PIN:** typed while the phone's keyring still asks for its password, it waits for the answer and says so, instead of failing after a few seconds. The password can be typed at leisure; RecorderCtrl then opens by itself.

**Very large text:** titles of pages and of the sheets from the bottom wrap beside the buttons instead of being cut off or covered.

Tested on a PC with the phone's system and a made-up sound: every page, light and dark, in normal and in very large text, in English, German and French, upright and on its side; the keyring shut, refused, and opened after 25 seconds, with and without a PIN, with the recordings and their names there again; the PIN page with a keyboard and by touch, "Forgot PIN?" refused and agreed to; 400 starts, half of them locked. On a Fairphone 6: the update from 1.0.25 with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: the phone's microphone, its own password prompt and fingerprint reader.

## v1.0.25 (2026-12-30)

With the phone on its side, the page for your PIN goes back to its top after a wrong PIN, so you see "Wrong PIN" or how long to wait. Before, that text stayed out of sight when you had scrolled down to the lower digits. The turning circle that shows RecorderCtrl is busy is visible again. Checked on a Fairphone 6 with made-up data and a test build of the same code: updated from 1.0.24 with a PIN, a wrong PIN refused, PIN changed, after a restart the old one is refused and the new one opens. On a PC with the phone's system: the lock page on its side at two text sizes with wrong PINs, the wait and the right PIN, the circle, and 100 starts with and without a PIN. Not tried: turning the phone itself, a real finger.

## v1.0.24 (2026-12-30)

"Forgot PIN?" says what it waits for, and erases nothing when RecorderCtrl was opened or locked again in the meantime. With a real keyboard, Enter on the lock page gives your PIN instead of typing a digit once more. Long headings in the settings take a second line, and the privacy text says plainly that RecorderCtrl never connects to the internet.

## v1.0.23 (2026-12-29)

on "Trim or cut" both handles follow your finger, also to the right. Before, the start could only be set with the + button: pulled slowly it stayed at the beginning, pulled quickly the page closed. Swiping back from the left edge still works above and below the handles.

Checked on a PC with the phone's system and a stand-in for a finger: both handles, slowly and quickly, close together, in two text sizes, and the length of the piece that is kept. On a Fairphone 6, with made-up recordings and a test build of the same code: update from 1.0.22 with a PIN, a wrong PIN refused, trimming with the buttons, large text. Not tried: a real finger and the real microphone with this version.

## v1.0.22 (2026-12-29)

Two recordings copied into the app's folder by hand at the very same moment are now two separate ones. Before, they shared one number inside the app, so that both could open together and renaming or deleting could meet the wrong one (found by reading the code).

**Better:** "Rename" has the cursor in its field, with the old name ready to be typed over.

**Better:** when you turn the phone while typing, or the keyboard opens, the field you type in stays in sight and you go on typing in it.

**Better:** with the phone on its side, pages scroll to their last line above the tabs, and the symbol on the Profile page is square again.

Checked on a Fairphone 6 with made-up recordings and a test build of the same code: update from 1.0.21 with a PIN, a wrong PIN refused, renaming, the transcript button, large text. The rest was checked on a PC with the phone's system: 30 recordings with the same time, each played, saved, shared, renamed and deleted on its own, also after a restart, and holding, tapping and scrolling with a stand-in for a finger. Not tried: turning the phone itself, a real finger, and the real microphone with this version.

## v1.0.21 (2026-12-28)

A recording you rename while the phone's keyring doesn't answer gets its bookmarks and date back once the keyring answers. Before, it could lose them. While the keyring hasn't answered yet, the list no longer says that there are no recordings.

**Fixed:** in "Correct this line" the text is whole again after the phone was turned; before, its last line could be cut off.

**Fixed:** the app PIN survives a change of the phone's keyring service (from gnome-keyring to oo7). Before, a PIN changed after such a switch could end up in the keyring twice. Also closed: in rare cases a check at the start could keep the app from opening (seen in another Ctrl app, not in this one).

Checked on a Fairphone 6 with a made-up sound in place of the microphone: update from 1.0.20 with a PIN and a recording, PIN changed, old PIN refused, the recording still there. The rest was found and checked on a PC with the phone's system.

## v1.0.20 (2026-12-28)

Play on a recording further down the list no longer makes the page jump up to the first ones.
- **Fixed:** A page could keep old contents until your next touch, when the end of a touch was missed.

## v1.0.19 (2026-12-27)

When the app lock comes on while your PIN is being checked or while "Turn off app lock" is still at work, the lock now stays on and the PIN is asked again; before, the lock could go off anyway (found by reading the code). Unlocking with your fingerprint: the app asks for your finger on every lock while it is in front, stops asking when you leave it, and tries once more when another program has the reader. Before, the reader could stay busy after you left, so that nothing else could use it. After this update the app asks for your PIN once before your fingerprint opens it again. Saving a recording or your settings to a file that exists already no longer leaves a cut-off file when the phone's storage is full. When the app locks while you are changing your PIN and a finger opens it again, the current PIN is asked first once more; before, a new PIN could be set without it. When you turn on "Unlock with fingerprint" and leave Settings before you touch the reader, the question for your finger ends; before, it went on, and a later touch still turned it on. The dots of a long PIN fit on the screen with very large text too, and the delete key of the PIN page has a name for screen readers. Short messages at the bottom are no longer broken inside a word, and long ones stay inside their frame. With very large text, pages are no longer wider than the screen: long words go on a second line.

Checked on a PC with the phone's system: the pages and the questions at three text sizes in four languages, a recording from a test tone, a full disk, the lock coming on while the PIN is checked or changed, and the fingerprint with a stand-in reader. Checked on a Fairphone 6: the update keeps your PIN; a wrong PIN, changing the PIN, and the lock page in large text. Not tried: a real finger, a screen reader. No recording was made with the real microphone for this version.

## v1.0.18 (2026-12-26)

**Fixed:** A recording that can't be deleted completely stays in the list, and RecorderCtrl says so; before, it could disappear from the list while its file was still there (found by reading the code). No other program can start a recording any more: that takes a tap in RecorderCtrl. Turning on fingerprint unlock asks for your PIN first. Leaving the page for turning off the app lock while your PIN is still being checked now leaves the lock on. Tried on a Fairphone 6 with a test tone instead of the microphone and a stand-in for the fingerprint reader; a real finger was not tried.

## v1.0.17 (2026-12-25)

A finished recording that can't be read at the moment it's saved is kept: RecorderCtrl says so and tries again at its next start. Its file was deleted before, going by the code. The keys of the PIN page stay in place while its text changes; at large text, taps could miss. New: short vibrations on tabs, switches and PIN keys, and a firmer one for a wrong PIN, in the same places as on Android. They follow the phone's own feedback setting. Not tried: a real microphone, fingerprint.

## v1.0.16 (2026-12-25)

Stopping a recording never waits for the phone's sound service any more. When that service stopped answering, "Stop and save" could hang, and the recording only came back at the next start. What was recorded up to then is now saved at once; this was seen with a test tone that stopped coming. A recording that you paused and then stopped took five seconds to save, and up to a second at its end could be missing; this was so in every earlier version. RecorderCtrl now says when no sound is coming in, and when a recording can't be played because the sound service doesn't answer. Pause and stop also work then. Not tried: a real microphone, and calls while recording.

## v1.0.15 (2026-12-25)

Security: a damaged or missing file of the app lock no longer opens RecorderCtrl: the lock has a second copy of its file and also asks the phone's keyring. While the app is locked, open menus and windows are hidden too. A damaged list of recordings or damaged settings are kept as a copy and told once, and what can still be read stays; transcribing while charging is then off until you turn it on again. Names and bookmarks that were set aside because the keyring didn't answer come back after the PIN. What can't be saved is told. A new entry saved while the keyring is silent is encrypted as soon as it answers, while RecorderCtrl runs or as it closes. The keys on the PIN page stay in place while the text above them changes. "Forgot PIN?" only takes the lock off when every recording, copy and setting is gone. Tested only automatically: transcripts, a recordings folder that can't be read for a moment (names and bookmarks now stay), a full phone, and deleting that fails. Tested on a phone with test tones, not with the microphone or the fingerprint.

## v1.0.14 (2026-12-24)

"Forgot PIN?" says exactly what is erased and asks twice, after your phone's password. After wrong PINs, a wait that is over no longer starts again when you open RecorderCtrl again. If the phone's keyring doesn't answer, RecorderCtrl says so instead of counting your PIN as wrong. Dutch, French and German texts in the app store and the launcher.

## v1.0.13 (2026-12-23)

New: correct a transcript. Tap the pencil, then a line, to listen to it, change it or remove it. The corrected text is used for search and in the exported files.

## v1.0.12 (2026-12-23)

A recording that is cut off, for example by a crash, now keeps its sound: in Opus a short one was lost, in the other formats the last seconds could be. If "Forgot PIN?" is interrupted, RecorderCtrl finishes it at the next start, before anything shows.

## v1.0.11 (2026-12-23)

"Forgot PIN?" now deletes your recordings first and takes the app lock off last; if something can't be deleted, the lock stays on. With large text the timer stays inside its ring and nothing is cut off any more, and file sizes use a decimal comma in Dutch, French and German.

## v1.0.10 (2026-12-22)

**New:** Settings > Privacy and security > "Name in the media controls": the phone's media controls can show the recording's name instead of "Playing a recording" (off by default; not offered while the app lock is on). Tapping the tab you are on scrolls back to the top; messages at the bottom wrap instead of being cut off.

## v1.0.9 (2026-12-18)

The app lock is harder to get around: the PIN is also tied to a secret in the phone's keyring, the lock stays on when its settings file is removed, the app locks when the phone's screen locks. PINs of 10 to 12 digits fit on the lock screen. Messages appear above the tab bar.

## v1.0.8 (2026-12-16)

Final review on a real phone: layout and text fixes (labels no longer cut off, in all four languages), lower idle CPU use where found, and screenshots for GNOME Software. Details in the commits.

## v1.0.7 (2026-12-15)

The floating tab bar sits lower: 12 px above the bottom edge instead of higher up, with lists, mini player, buttons and toasts moved along.

## v1.0.6 (2026-12-15)

Fixes from a security review and testing on a real phone: the app lock checks one PIN at a time (also for Enter on a keyboard), plus app-specific fixes listed in the commits.

## v1.0.5 (2026-12-15)

Full review: memory leaks fixed, lower idle battery use, smoother scrolling with the Android blur, text grows with the system text size, no keyboard popping up on page open, a "Run in the background" switch where the app can run in the background, translations and dates in your language, and many smaller look and stability fixes.

## v1.0.4 (2026-12-14)

Screens line up with the Android app: content and top bars 20 px from both edges, no doubled top bar padding.

## v1.0.3 (2026-12-14)

The Ctrl Tonal look of the Android app: colours from one tone (colour from the system accent by default), floating tab bar, new Record ring colours, new cards and top bars, new app icon, system fonts.

## v1.0.2 (2026-12-14)

The Share button icon now shows; the open-source licences sheet wraps cleanly.

## v1.0.1 (2026-12-13)

The app could make two encryption keys at once and lose data sealed with the first.

## v1.0.0 (2026-12-13)

First release.
