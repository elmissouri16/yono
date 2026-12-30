# Third-party notices

Yono contains the following work by others.

| What | Where | Licence |
|---|---|---|
| [tinyasr](https://github.com/dkaraush/tinyasr), library and the `en-ru-uk`, `tinypar` and `tinylid` models, and the language models Yono downloads from it | `vendor/tinyasr`, `assets/models` | Apache License 2.0, in `vendor/tinyasr/LICENSE` |
| [Silero VAD](https://github.com/snakers4/silero-vad) model | `assets/models/silero_vad.onnx.gz` | MIT |
| [Whisper](https://github.com/openai/whisper) tiny encoder, which `tinylid` is made from | `assets/models/tinylid.bin.gz` | MIT |
| [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp), in [Hex's version](https://github.com/anomalyco/transcribe.cpp), with [ggml](https://github.com/ggml-org/ggml), miniz and Silero VAD | Cargo dependency | MIT, in `assets/licences/transcribe.cpp-LICENSE.txt` and `transcribe.cpp-THIRD-PARTY-LICENSES.md` |
| [Parakeet](https://huggingface.co/nvidia/parakeet-unified-en-0.6b) speech model, as [converted for transcribe.cpp](https://huggingface.co/handy-computer/parakeet-unified-en-0.6b-gguf) | Downloaded with "More accurate", not in the app | Licensed by NVIDIA Corporation under the NVIDIA Open Model License, in `assets/licences/parakeet-LICENSE.txt` and `parakeet-NOTICE.txt` |
| [Rune](https://github.com/anomalyco/rune) | Cargo dependency | See `LICENSE` and `THIRD_PARTY_NOTICES.md` in its repository |

Changes to tinyasr's source are marked "Yono's addition" or "Yono's change", in `src/lib.rs`, `src/model.rs`, `src/context.rs` and `src/session.rs`.

tinyasr's models were trained primarily on [YODAS v3](https://huggingface.co/datasets/espnet/yodas3) (ESPnet,
[CC BY 3.0](https://creativecommons.org/licenses/by/3.0/)). Its dataset card lists the sources.

The way Yono pastes text follows [Hex](https://github.com/anomalyco/hex) (MIT).
