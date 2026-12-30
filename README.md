# Yono

Local voice dictation for the Mac. Hold **⌥ Space**, speak, let go, and the text lands in the app you're using.
Speech is turned into text on your Mac and never leaves it. Yono uses the internet only to look for a new version, from
GitHub, once a day (there is a switch), and to download a language you ask for, from GitHub, or the large model, from
Hugging Face.

- **Hold** to dictate, or **tap** to start and tap again to stop.
- **Escape** cancels, and deletes what was typed while you spoke. You still find it in History.
- History, your words, and settings are in the window. Yono itself lives in the menu bar: its icon
  turns green while it listens, a click opens the window, and a right-click shows the menu. Closing the window leaves
  Yono running, and takes it out of the Dock.
- You pick when text appears, in Settings: when you finish, sentence by sentence, word by word, or instantly, the moment
  you say it.
- 89 languages and variants. English, Russian and Ukrainian are built in; the others are downloaded once (30 to 40 MB)
  under **Languages**. With more than one, Yono hears which one you speak.
- **More accurate**, in Settings, writes English with a large model: about a third fewer mistakes. It is downloaded once
  (477 MB) and deleted when you turn it off. Other languages stay as they are.
- Names and terms you add under **My Words** are listened for. What Yono still gets wrong, **Replacements** puts
  right.
- Names in the window you write in are listened for too. Yono reads its text when you start talking, uses it for that one
  dictation, and saves and sends nothing. Password fields, password managers and Yono itself are skipped. The switch is under
  **My Words**.
- When you put a name right after dictating it, Yono offers to add it to **My Words**, there and in the menu bar. For that
  it reads the text field for a minute after each dictation, and keeps only the corrected word. The switch is under **My Words**.
- "Um", "uh" and words said twice by accident ("the the") are left out.
- Commands, each said on its own: "new line", "new paragraph", "bullet point", "question mark", "exclamation mark" and
  "all caps" before a word. "Scratch that", "undo that" or "delete that" deletes the sentence before it, also one from the last
  dictation if it is still right before the cursor. "Scratch everything" deletes the whole dictation.
- **Apps** is for writing differently in some of them: without a full stop at the end, as in a chat, or in small letters
  without punctuation. When text appears can differ there too.
- In the middle of a sentence, Yono starts without a capital letter and ends without a full stop.

- Yono updates itself, from **Settings** or the menu bar. It takes only a version signed with the same key as itself.

Built with [Rune](https://github.com/anomalyco/rune) and [tinyasr](https://github.com/dkaraush/tinyasr). The large model is NVIDIA's
[Parakeet](https://huggingface.co/nvidia/parakeet-unified-en-0.6b), run by [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp).

## Install

Get **Yono.dmg** from the [latest release](https://github.com/elmissouri16/yono/releases/latest) and drag Yono to Applications.
It needs a Mac with Apple silicon and macOS 13 or later. Apple hasn't checked it, so the first time macOS refuses to open it:
go to System Settings, Privacy & Security, and choose **Open Anyway**.

## Build and run

Needs a Mac and Rust ([rustup](https://rustup.rs) picks the right version by itself).

```sh
./setup.sh              # once: gets cmake into target/tools, which the large model's engine is built with
./bundle.sh             # builds target/bundle/Yono.app
open target/bundle/Yono.app
```

macOS asks for two permissions: **Microphone**, to hear you, and **Accessibility**, to paste into other apps.
Accessibility is also what lets Yono read the names on screen. Without it, the text is left on the clipboard for you to paste.

`bundle.sh` signs the app with a key that `signing.sh` makes for this Mac the first time, in its own keychain
(`~/Library/Keychains/yono-signing.keychain-db`), which it adds to your keychain list. That way macOS keeps the
permissions across builds. `./signing.sh --remove` undoes it. To share the app, sign it with a Developer ID instead:
`./bundle.sh --sign-identity "Developer ID Application: …"`.

No icon in the menu bar? On a Mac with a notch, a full menu bar hides the ones that don't fit. Hold ⌘ and drag others
away to make room.

## Check

```sh
cargo test      # logic, clipboard and a real transcription
./check.sh      # dictates WAV files through the whole app, without a window or microphone (--network: also downloads French, --large: the large model)
./shots.sh      # renders every screen to target/shots
target/debug/yono transcribe FILE.wav --language en,ru     # or --accurate, with the large model
cargo test --release speed -- --ignored --nocapture   # how fast it is here
YONO_LARGE=FILE.gguf cargo test the_large_model -- --ignored   # typing with the large model
```

Settings and history are in `~/Library/Application Support/Yono`. Recordings are never written to disk.

## Release

`./release.sh "What is new"` builds the version in `Cargo.toml` and puts it on GitHub, where every Yono finds it. It has to be
signed with the same key as the one before.

## Licence

[MIT](LICENSE). The parts by others have their own: see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
