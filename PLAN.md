# Yono: local voice dictation for the Mac

Hold a key, speak, let go, and the text lands in whatever app you're using. Nothing leaves the machine.
An alternative to [Hex](https://github.com/anomalyco/hex): Rune for the desktop app, tinyasr for the model.

"Yono" is a working name taken from this folder.

## Decisions

| Topic | Choice | Why |
|---|---|---|
| Base | New small app, grown from Rune's `examples/hello` | Hex is also a Rune app (MIT), but it carries many engines, Annotate, meetings and mobile apps. We use it as a reference, not a fork. |
| Platform | macOS first | It is the machine we can test on. Rune and tinyasr both support Windows and Linux, so only paste needs porting later. |
| Rune | Git dependency pinned to `6346b81` (`dev`) | Rune is pre-release and asks apps to pin a rev. |
| tinyasr | Copy `src/` into `vendor/tinyasr` from `c2e03f2`, keep its Apache-2.0 licence | The repo is about 2 GB because of its models. A git dependency would make every build machine fetch it. |
| Model | Bundle `en-ru-uk` + Silero VAD + tinypar (about 36 MB zipped) | Works offline at first launch, with no downloader to build. |
| When to transcribe | After the key is released | Fast enough (see below), and simpler than live text. |

## What was measured

Throwaway test on this Mac (M3 Pro), 4 threads, English, clean synthetic speech from `say`:

| Clip | Time to text |
|---|---|
| 5.6 s | 89 ms |
| 9.0 s | 139 ms |
| 25.7 s | 328 ms |

- Loading the model takes 128 ms. Peak memory was about 200 MB.
- Punctuation, "$9", "3:30" and "Kubernetes" came out right.
- "Postgres" came out as "Postger's", and tinyasr's vocabulary hint at its default strength did not fix it.
  So v1 uses find-and-replace for names, not the hint.
- Not yet measured: a real voice, a real microphone, background noise.

## What v1 does

1. **Hold to talk.** Default Option+Space, changeable. A quick tap switches to hands-free until the next tap. Escape cancels.
2. **Small floating pill** while recording: live level bars, then "Transcribing", then it disappears. It never takes focus.
3. **Paste at the cursor**, then restore the previous clipboard. If paste is blocked, the text stays on the clipboard and the pill says so.
4. **Main window** with History (search, copy, delete), Replacements and Settings (shortcut, microphone, language, open at login).
5. **Menu bar icon** with Start dictation, Paste last, Open and Quit.
6. **First run** asks for Microphone and Accessibility, and shows live status for each.

Audio is held in memory only and dropped after transcription. History is text, kept 7 days by default.

**Not in v1:** live text while speaking, AI rewriting, per-app rules, meetings, screen recording, automatic
language detection, Windows and Linux.

## What v0.2 adds

- **A smaller pill without text**, under the menu bar. Live words in it were tried, and covered what was being written.
- **When text appears** is a setting. At the end (the default) is pasted. By sentence and by word follow the microphone
  with tinyasr's `Session` and type key events, since ⌘V can't be pressed while the shortcut is held. By word types a
  word once two guesses in a row agree on it, and corrects the open sentence with Backspace. It never deletes after a
  click or a change of app, and waits for whole sentences in scripts where Backspace isn't one character.
- **Languages** (`src/packs.rs`). Models come from tinyasr's repository at the vendored commit and are checked against
  their git id. `tinylid` tells the user's own languages apart.
- **Cleaner text**, all in `src/text.rs`: thinking sounds, spoken line breaks, and a full stop where a take trails off.

## How it fits together

```
shortcut (Rune) ─► session state machine ─► AudioInputStream (Rune, 16 kHz mono samples)
                        │                            │ on release
                        ▼                            ▼
                   floating pill             worker thread: tinyasr
                                                     │ text
                                     replacements ─► paste ─► history
```

```
yono/
  src/main.rs          app setup, menu bar, `yono transcribe`, scenes for --snap
  src/app.rs           state, and everything that changes it
  src/session.rs       what a press, release and result mean (pure, no OS calls)
  src/mic.rs           microphone stream, loudness, WAV reading
  src/engine.rs        worker thread that owns the tinyasr models
  src/text.rs          replacements and spacing
  src/macos.rs         clipboard save, Cmd+V, clipboard restore, permissions
  src/store.rs         settings and history as JSON, written off the UI thread
  src/pill.rs          the floating pill
  src/ui.rs            History, Replacements, Settings
  check.sh             dictates WAV files through the whole app, headlessly
  shots.sh             renders every screen to PNG
  vendor/tinyasr/      library source and licence
  assets/              model files and icon
```

| Need | Use | Status |
|---|---|---|
| Hold and release | `App::global_shortcut_hold` | In Rune |
| Pill | `App::overlay` (non-activating panel) | In Rune |
| Microphone and level bars | `AudioInputStream` with `on_samples` | In Rune |
| Menu bar, open at login | Rune's tray and `rune::login_item` | In Rune |
| `.app` bundle | `rune bundle` | In Rune |
| Pressing Cmd+V in another app | macOS `CGEvent`, about one small file | **We write this**, following Hex's |

## Milestones

Each one ends with something that runs, and a check.

**1. Skeleton.** Copy `examples/hello`, pin Rune, vendor tinyasr, add the model files.
*Check:* `cargo test` passes and `--snap` writes a PNG.

**2. Audio to text.** Engine thread, WAV conversion, and a `yono transcribe file.wav` command.
*Check:* fixture clips give the expected text, and a 10 s clip takes under 300 ms.

**3. Dictation loop.** State machine, recorder and pill, driven by a WAV file in place of the microphone.
*Check:* a headless test presses, "speaks" a WAV, releases and reads the text. Also covers cancel, too-short,
silence, denied microphone and unplugged microphone.

**4. Real desktop.** Global shortcut, paste, clipboard restore, permissions, menu bar.
*Check:* by hand in TextEdit, a browser, a terminal and VS Code. You grant the two macOS permissions.

**5. Windows and settings.** History, Replacements, Settings, onboarding.
*Check:* PNGs of every screen in light and dark, an element-tree check for labels, and scripted clicks.

**6. Package.** Icon, Info.plist text, `rune bundle`, README and licence notices.
*Check:* the built app launches from /Applications and dictates with Wi-Fi off.

## What headless checks can't prove

Screens, states, transcription and the whole loop up to the paste can be checked without a display. The real
microphone, the system-wide shortcut, and pasting into other apps cannot, so milestone 4 needs a session at this Mac.

## Risks

- **Accuracy on real speech.** tinyasr's own benchmark gives 7.8% word errors on English read speech (FLEURS) and
  13.5% on Common Voice. Test your voice at the end of milestone 2, before building the rest. The engine sits
  behind one small interface, so a larger model could replace it.
- **Paste permission.** Hex's source notes that macOS 27.3 separates "send keystrokes" from Accessibility. Check for
  it, and always leave the text on the clipboard if refused.
- **Shortcut choice.** Rune handles key combinations and double-tap modifiers. Holding a single key such as Fn or
  right Option would need our own key listener, so it waits.
- **Rune changes quickly.** Stay on the pinned rev and update on purpose.
- **Disk space.** This Mac has about 15 GB free. Trim debug info in dev builds and remove the local `rune/` reference
  clone (483 MB) once Cargo has its own copy.

## After v1

Live text while speaking comes first. tinyasr supports it, and the microphone stream already delivers samples as they
arrive. Then more languages with automatic detection, single-key hold, and Windows and Linux.
