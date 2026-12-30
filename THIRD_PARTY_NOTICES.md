# Third-party notices

Yono contains the following work by others.

| What | Where | Licence |
|---|---|---|
| [tinyasr](https://github.com/dkaraush/tinyasr), library and the `en-ru-uk`, `tinypar` and `tinylid` models, and the language models Yono downloads from it | `vendor/tinyasr`, `assets/models` | Apache License 2.0, in `vendor/tinyasr/LICENSE` |
| [Silero VAD](https://github.com/snakers4/silero-vad) model | `assets/models/silero_vad.onnx.gz` | MIT |
| [Whisper](https://github.com/openai/whisper) tiny encoder, which `tinylid` is made from | `assets/models/tinylid.bin.gz` | MIT |
| [Rune](https://github.com/anomalyco/rune) | Cargo dependency | See `LICENSE` and `THIRD_PARTY_NOTICES.md` in its repository |

Changes to tinyasr's source are marked "Yono's addition" or "Yono's change", in `src/lib.rs`, `src/model.rs`, `src/context.rs` and `src/session.rs`.

tinyasr's models were trained primarily on [YODAS v3](https://huggingface.co/datasets/espnet/yodas3) (ESPnet,
[CC BY 3.0](https://creativecommons.org/licenses/by/3.0/)). Its dataset card lists the sources.

The way Yono pastes text follows [Hex](https://github.com/anomalyco/hex) (MIT).
