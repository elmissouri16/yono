# Spoken actions: is a tiny function-calling model worth it?

Research of 30 December 2026, extended the same day with a closer look at FunctionGemma ([section 5](#5-functiongemma-up-close)).
Reading only: nothing was downloaded, built or timed here. "Maker" means the figure comes
from whoever made the model. "Estimate" means I worked it out myself.

## Answer

**Decided on 30 December 2026: actions only need English.** That removes the language objection to the models below, but not
the main one, that they fire wrong actions.

**Spoken actions: worth a small first version. A language model for them: not now.**

- Small enough models exist. The best known, Needle 3, is 35 MB plus an engine of about 2 MB.
- They are not reliable enough. In the one careful independent test, **half of the actions Needle 3 fired were wrong**,
  and it scored the same as plain keyword matching. Its confidence score did not separate right from wrong.
- **FunctionGemma is not a better choice than fixed phrases here.** As published it acts on about one in four requests that
  no action fits, and picks the right one of 16 only half the time. Tuning helps a lot, but the usual file is 242 MB, three
  times the app. [Section 5](#5-functiongemma-up-close) says when that would change.
- A separate "action" key with phrases the user sets up removes most of the problem and adds almost nothing to the app.

Build that first. Test a model later, only on what fixed phrases miss.

## 1. The models

Scores in different columns can't be compared: each test is different. Even the same benchmark differs by who runs it.
LFM2.5-350M gets 21.9 on BFCL v4 from its maker and 59.1 from Cactus.

| Model | Size | Smallest usual file | Licence | Accuracy, from the maker | Accuracy, from others | Languages |
|---|---|---|---|---|---|---|
| [Needle 3](https://huggingface.co/Cactus-Compute/needle3) (Sep 2026) | 121M | [35.3 MB](https://huggingface.co/Cactus-Compute/needle3/tree/main); maker says 8 to 29 MB | Apache 2.0 | [Mobile Actions 86.0, DroidCall 47.0, BFCL v4 50.2](https://cactuscompute.com/needle) | [54.5 in a sealed test](https://github.com/9592-Solutions/needle3-tool-calling-test); 75.3 from the TACT authors | English; 6 West European claimed. [No Cyrillic](https://github.com/cactus-compute/cactus/issues/147) |
| [TACT](https://github.com/Glimmer-X/TACT-tiny-function-calling-model) (Nov 2026) | 7.4M | 2.39 MB | MIT | 80.3, own device-control tests | none found | English |
| [Needle 2](https://huggingface.co/Cactus-Compute/needle2) (Jul 2026, replaced) | 45M | 14 MB | Apache 2.0 | Mobile Actions 63.5, DroidCall 17.0 | 77.0 from the TACT authors | not checked |
| [NeuDecide](https://github.com/neuphonic/neudecide) (Oct 2026), takes sound, not text | 55.5M | 43 MB | Apache 2.0 | 75.5 right action, 37.5 fully right, spoken, 10 actions | none found | English |
| [FunctionGemma](https://ai.google.dev/gemma/docs/functiongemma/model_card) (Dec 2025) | 270M | [242 MB](https://huggingface.co/unsloth/functiongemma-270m-it-GGUF) | [Gemma terms](https://ai.google.dev/gemma/terms) | Mobile Actions 58, or 85 after tuning; BFCL simple 61.6 | 54.3 from the TACT authors; [29.3, or 76.5 after tuning](https://arxiv.org/abs/2609.25373); more in section 5 | English; others only after tuning |
| [LFM2.5-230M](https://huggingface.co/LiquidAI/LFM2.5-230M) (Jun 2026) | 230M | 149 MB | LFM 1.0 | BFCL v4 21.0 | Mobile Actions 69.3, DroidCall 11.5 (Cactus) | 10, no Russian |
| [LFM2.5-350M](https://huggingface.co/LiquidAI/LFM2.5-350M) (Mar 2026) | 350M | 219 MB | LFM 1.0 | BFCL v4 21.9 | 66.6 from the TACT authors | 9, no Russian |
| [Granite 4.0 350M](https://huggingface.co/ibm-granite/granite-4.0-350m) (Oct 2025) | 350M | 228 MB | Apache 2.0 | not checked | BFCL v4 13.7 (Liquid) | not checked |
| [LittleLamb Tool-Calling](https://huggingface.co/MultiverseComputingCAI/LittleLamb-ToolCalling) (Apr 2026) | 290M | 587 MB, not quantised | Apache 2.0 | BFCL v4 51.6, while "thinking" (slow) | none found | English |
| [Falcon-H1-Tiny Tool-Calling](https://huggingface.co/tiiuae/Falcon-H1-Tiny-Tool-Calling-90M-GGUF) (Jan 2026) | 90M | 68 MB | Falcon licence | not confirmed | none found | English |
| [Qwen3.5-0.8B](https://huggingface.co/Qwen/Qwen3.5-0.8B) (Feb 2026) | 0.8B | 507 MB | Apache 2.0 | not checked | 75.9 from the TACT authors | many, not checked |
| [MiniCPM5-1B](https://huggingface.co/openbmb/MiniCPM5-1B) (May 2026) | 1B | 688 MB | Apache 2.0 | not checked | none found | English, Chinese |

The [TACT authors' figures](https://glimmer-x.github.io/TACT-tiny-function-calling-model/#results) are the mean of four
test sets, 2,014 requests. The authors compete with the models they test, so they are not neutral.

**Licences.** Shipping in the app or downloading on demand:

- MIT and Apache 2.0 allow both.
- Gemma's terms allow both, with duties listed in section 5.
- LFM 1.0 is free for commercial use only [below 10 million dollars of yearly revenue](https://huggingface.co/LiquidAI/LFM2.5-350M/raw/main/LICENSE).
- Hammer2.1-0.5B and xLAM-2-1B (which really has 1.5B) score well but are for non-commercial use only. Leave them out.

**Needle 3 in detail.** The [sealed test](https://github.com/9592-Solutions/needle3-tool-calling-test/blob/main/RESULTS.md)
(23 September 2026) used 600 typed requests and two made-up apps with five tools each. The weights it tested are the ones
offered today (same checksum); the engine has moved on since.

| | Right overall | Acted correctly | Correctly did nothing |
|---|---|---|---|
| Needle 3 | 54.5% | 39% | 70% |
| Keyword matching | 55.5% | 56% | 55% |
| Always doing nothing | 50% | 0% | 100% |
| DeepSeek V4 Flash (large, online) | 77.5% | 92% | 63% |

- 118 of the 235 actions it fired were wrong. Keeping only those with confidence of 0.99 or more still left 34 of 82 wrong.
- "My car crashed I need help" stopped the vacuum cleaner.
- The do-nothing requests were tricky ones, such as "don't start vacuum". Ordinary dictation was not tested.
- A [second test](https://github.com/YogeshSen24/needle3-toolcalling-benchmark) (110 cases, one author) got 36% exact
  calls, or 48% after tuning the setup. 61% of its high-confidence answers were wrong.
- With 25 tools it [picked unrelated ones](https://github.com/cactus-compute/cactus/issues/166), and the order of the list
  changed the answer. The maker confirms that order matters.

**TACT in detail.** Its size is remarkable, but all 2,014 test requests expect an action (I counted). Whether it can do
nothing is unmeasured, and that is what matters most here. It is five weeks old, with one star on GitHub.

**NeuDecide in detail** (missed in the first round). It goes from sound straight to an action, without text in between, so
it would run beside the speech model. All figures are the maker's.

- 46 ms an action and 159 ms to load on a MacBook Pro M3, 146 to 174 MB of memory.
- The maker says it can fire on noise, has no usable confidence score, wants at most 10 actions, and is weaker at
  open-ended gaps.
- It needs ONNX Runtime ([22.5 MB compressed](https://pypi.org/project/onnxruntime/#files)) and a Rust version of its Python
  code. The weights are behind a free sign-in at Hugging Face.

**Tuning.** Every model takes a list of functions it has never seen. We can't tune for each user's own actions, but we can
tune once on many made-up lists. That has been done and measured: see section 5. It can still fall short on new
actions: [Eve](https://github.com/denskrlv/eve-lm), a similar 32M model with no published weights yet, gets 83% exact on
familiar tools and 57% on new ones.

**Misheard speech.** One [study](https://arxiv.org/abs/2610.17619) (October 2026) measured correct calls falling from 82%
with perfect text to 72 to 75% with recognised speech. Wrong numbers and lost "not"s did the most damage.

**Speed on Apple Silicon.** Little is published:

- Needle 3: one user's [Mac report](https://github.com/cactus-compute/cactus/issues/136) shows 648 tokens a second read,
  790 written, 83 MB of memory. Estimate: about 0.1 s if the action list stays loaded, about 0.9 s if it is read again.
- LFM2.5-350M: [10,400 read and 328 written](https://www.liquid.ai/blog/lfm2-5-350m-no-size-left-behind) on an M1 Max's
  graphics chip, unquantised, with 940 MB of memory (maker). Estimate: about 0.15 s an action.
- TACT: none. Its page says 2,014 requests take about three minutes on a laptop, so roughly 0.1 s each (estimate).

- FunctionGemma: section 5 has a measured M3 Pro speed for its twin, Gemma 3 270M.

I found no figure for a base M1, for any of them.

## 2. Running one inside the app

| Way | What it adds | Trouble |
|---|---|---|
| Cactus engine (Needle only) | [2.4 MB library](https://huggingface.co/Cactus-Compute/cactus/tree/main/releases/4.2.2/macos-arm64) before linking, 35 MB weights | [Source is private](https://github.com/cactus-compute/cactus/issues/189): a closed program inside an app that promises privacy. One model per process. Must be reset between requests |
| Own Rust code for TACT | 2.4 MB weights, little code | We'd write and maintain it. The [browser version](https://github.com/Glimmer-X/TACT-tiny-function-calling-model/blob/main/docs/engine/tact.js) is one 9 KB file, so it is feasible |
| llama.cpp through [llama-cpp-2](https://crates.io/crates/llama-cpp-2) | The [official Mac download](https://github.com/ggml-org/llama.cpp/releases) is 18 MB compressed, tools included; one app needs less (not measured) | C++ build, frequent changes. Models start at 68 MB |
| [candle](https://crates.io/crates/candle-core) | Not found | Pure Rust, but each model needs its code there. It has [Gemma 3, also quantised](https://github.com/huggingface/candle/tree/main/candle-transformers/src/models), so FunctionGemma should run (not tried) |
| MLX through [mlx-rs](https://crates.io/crates/mlx-rs) | [47 to 83 MB](https://pypi.org/project/mlx-metal/#files) compressed | Would roughly double the app. Unofficial bindings |
| ONNX through [ort](https://crates.io/crates/ort) | 24 MB installed from Homebrew; a trimmed build is smaller | The crate is still a release candidate |
| Core ML | No engine, it is in macOS | Someone has to convert the model. FunctionGemma is [converted](https://soniqo.audio/guides/function-calls) (283 MB), but with room for only [128 tokens](https://github.com/soniqo/speech-swift/blob/main/docs/models/function-gemma.md), actions included: too few for ten actions |

**Memory.** Needle 3: 83 to 146 MB. FunctionGemma: 551 MB on a phone. LFM2.5-350M: 940 MB unquantised.

**Time to load.** No Mac figure for any of these. Needle 3 took 3 s to set up on a Windows PC, in Python. The speech model
takes 128 ms (`PLAN.md`). A model would have to stay in memory to feel instant.

## 3. Without a language model

**Fixed phrases with gaps** ("search for …", "open …"). In the sealed test, Home Assistant's phrase templates never fired
wrongly in 150 do-nothing requests, but caught only 21 of 150 free phrasings. That is the trade: very safe, but you must
say the phrase. Here the user writes the phrases, so they know them. A gap can hold any text, or an app from the list of
installed ones. Size: none. Speed: far below 10 ms; the test's keyword matcher took 0.5 to 3 ms, in Python.

**Fuzzy and sound-based matching** catches misheard phrases. `src/names.rs` already does this for names in English: it
compares sounds, then counts differing letters. Actions add one easy rule: do nothing if two actions are nearly as close.
With actions in English only, this works for all of them from the first version. I found no published accuracy for it.

**A small embedding model** picks the closest action by meaning, so "fire up my mail" could find "open Mail".

- Best fit: [blink-8M](https://huggingface.co/minishlab/blink-8M) (November 2026, MIT, English). 31 MB, or about 8 MB
  stored as 8-bit (estimate). It has an official Rust library.
- Maker's speed on an M3 Pro: [30 ms to load, about a millionth of a second a text](https://github.com/MinishLab/model2vec-rs#performance).
- Accuracy is modest. An older, larger relative got [74% on 60 intents](https://minish.ai/packages/model2vec/results/)
  with 1,000 training examples. Counting words alone got 68%. A user would give two or three examples, so expect less.
- It can't fill gaps, and phrases with opposite meanings ("mute", "unmute") look alike to it (my judgement).
- macOS has its own [sentence embeddings](https://developer.apple.com/documentation/naturallanguage/nlembedding), older
  than Apple Intelligence and separate from it. Free to try; quality not checked.

[Laya](https://huggingface.co/convaiinnovations/laya) (September 2026) also only picks, and is far too big at 449 MB.

## 4. Telling an action from dictation

| Way | Good | Bad |
|---|---|---|
| **A separate key** | Dictation can never fire an action | A second key to remember |
| A word at the start ("computer, open Mail") | One key | Can be misheard or meant as text. With live typing, the words are on screen before we know |
| Only when it is all that was said | One key, no extra word | "Open Mail" may be meant as text |
| A classifier | Nothing to learn | Its mistakes are the ones we fear most |

What others do:

- [Wispr Flow](https://docs.wisprflow.ai/articles/4816967992-how-to-use-command-mode): a separate key for commands, off by
  default. Its [snippets](https://docs.wisprflow.ai/articles/5784437944-create-and-use-snippets) work inside dictation and
  are matched as written, with no guessing.
- [Spokenly](https://spokenly.app/docs/agent-mode): opens apps and web pages and runs Shortcuts, but never in its main
  mode. A mode starts by [key or first word](https://spokenly.app/docs/modes).
- Superwhisper: through a separate tool, [Macrowhisper](https://github.com/ognistik/macrowhisper), which matches the start
  or end of the text.
- macOS itself: [Voice Control](https://support.apple.com/guide/mac-help/use-voice-control-commands-mh40719/mac) has a
  command mode and a dictation mode, and [your own commands](https://support.apple.com/guide/mac-help/mchl9899c8a5/mac).
  [Vocal Shortcuts](https://support.apple.com/guide/mac-help/mchl0b0b8c01/mac) also run actions from a phrase.
- OpenSuperWhisper: spoken app opening was [built and then parked](https://github.com/my-monkeys/OpenSuperWhisper/pull/42)
  in July 2026. Its author wrote: "I added this feature to my local build and almost never use it."

One does let dictation trigger actions by guessing: [gibb.eri.sh](https://github.com/mpuig/gibb.eri.sh), with FunctionGemma
(section 5). It shows the model only about five actions at a time and can ask before acting. It publishes no accuracy, and
has not changed since December 2025.

## 5. FunctionGemma up close

**Verdict: no, it is not a better choice than fixed phrases for this app.** It would become one only if all of these hold:

1. It is tuned once on many made-up action lists, with many requests that nothing fits.
2. Its word list is cut to English, to about 75 MB (estimate), and it is an optional download.
3. It passes the marks in [the experiment](#the-experiment), above all on wrong actions.
4. It stays behind the action key and is asked only when no phrase matches.
5. Our code checks its answer: a gap may only hold words that were really heard.

**What it is.** Google's Gemma 3 270M, trained further for function calls. Google says it is
"[intended to be fine-tuned](https://ai.google.dev/gemma/docs/functiongemma/model_card) for your specific function-calling
task", not used as it comes.

**Versions.** I found no successor. Google's [release list](https://ai.google.dev/gemma/docs/releases) up to 17 December
2026 has none, and the smallest Gemma 4 is E2B, far bigger. The model page last changed in January 2026.

**Licence.** [Gemma terms](https://ai.google.dev/gemma/terms) of 1 April 2026. Gemma 4 has a freer licence; FunctionGemma
does not. If we ship it, or host a file for download (my reading, not legal advice):

- Give users a copy of the terms, and a "Notice" file with Google's exact sentence.
- Put the [forbidden uses](https://ai.google.dev/gemma/prohibited_use_policy) into our own terms as a binding rule, and tell users.
- Say clearly that the files were changed, if we tune or shrink them. A tuned version stays under the same terms.
- Google may end the licence if we break it, and reserves the right to restrict use, "remotely or otherwise".

If the app fetches it from someone else's page, that page hands it over, but the user is still bound, so show the terms
first. Google's own page needs a sign-in; copies such as Unsloth's don't.

**Size and what it costs in quality.** Quantising barely shrinks it, because 170 of its 270 million numbers are a table of
262,000 words in many languages.

| File | Size | Change in accuracy, all on tuned versions |
|---|---|---|
| 16-bit | 542 MB | the reference |
| 8-bit | 291 MB | [92.5 to 91.3](https://github.com/DenisovAV/litetune/pull/41) |
| 4-bit (Q4_K_M) | 253 MB | [91.1 to 88.3](https://huggingface.co/Katorin/functiongemma-270m-relay-tools) |
| 4-bit (Q4_0) | 242 MB | not found |
| 4-bit with a small word table, ONNX | [130 MB](https://huggingface.co/llmstudiofr/kwenti-k-functiongemma-270m) | 75.3 to 74.2. The cut to 24,415 words alone cost nothing |
| 4-bit, word table too (MLX) | [150 MB](https://huggingface.co/mlx-community/functiongemma-270m-it-4bit) and 33 MB of word lists | not found. One developer says 4-bit ["destroys"](https://github.com/akshayjadhav4/QueryFi) his tuning |
| 2 and 3-bit | [179 to 184 MB](https://huggingface.co/unsloth/functiongemma-270m-it-GGUF/tree/main); many "2-bit" files are still 237 | not found |
| English word table, 8-bit, rest 4-bit | about 75 MB (estimate) | nobody has published one |

Another 4-bit browser file [lost more, 64.9 to 58.5](https://huggingface.co/programmersingh/hisaab-functiongemma). The
130 MB file is for French and one app; it shows the method, and we can't use it as it is.

**Acting when it should do nothing.** This matters most:

| Test | Wrongly acts, as published | After tuning | By |
|---|---|---|---|
| BFCL "irrelevance" | 26% | | [Google](https://ai.google.dev/gemma/docs/functiongemma/model_card) |
| Nothing fits, 24 actions, only 20 requests | 20% | | [university study](https://www.mdpi.com/2079-9292/15/14/3175), July 2026 |
| Nothing fits, 305 requests, many different lists | 28% | **4%** | [independent project](https://github.com/theiyobosa/functiongemma-tool-calling-finetuning), Dec 2026 |
| Something is missing from the request, 285 requests | 61% | 24% | same |
| 8 fixed phone actions, wrong calls of any kind | 20% | [0.1 to 3.3%](https://huggingface.co/tobrun/functiongemma-270m-it-amos-mobile-actions) | one developer, Dec 2026 |

The 28, 4, 61 and 24% are my sums from the project's raw counts. Its price: the tuned model fails to act on 18% of
requests it should act on, up from 5%. Nobody has tested ordinary dictation.

**More actions, worse choice** (as published, the same [university study](https://www.mdpi.com/2079-9292/15/14/3175)):

| Actions in the list | 4 | 8 | 12 | 16 | 24 |
|---|---|---|---|---|---|
| Right action, no gaps | 81% | 67% | 58% | 51% | |
| Right action, some with gaps | 81% | | | | 41% |

So for 5, 10 and 25 actions expect about 77, 62 and 40% (estimate). In another test it was fully right in
[17% of cases with 5 file and git actions, 14% with 14](https://github.com/adityonugrohoid/edge-mcp-caller#results).
Tuned for one fixed list it copes: 88% with [33 actions](https://huggingface.co/Katorin/functiongemma-270m-relay-tools).
For a model tuned on many lists, nobody has published figures by list length.

**Accuracy before and after tuning on one fixed list:**

| Task | Before | After | By |
|---|---|---|---|
| Phone actions, 7 | 58 | 85 | Google. Others measure Google's tuned model at [90.3](https://arxiv.org/abs/2609.25373) |
| Phone actions, 15 | 29.3 | 76.5 | [independent paper](https://arxiv.org/abs/2609.25373) |
| Smart home, 6 | 38.8 | 96.7 | [Distil Labs](https://huggingface.co/distil-labs/distil-home-assistant-functiongemma), which sells tuning |
| Work chat, 11 | 38.2 | 82.7 | [one developer](https://huggingface.co/smehtagarv/agenttune-functiongemma-270m-v2) |

**Tuning once, for any list.** Yes, this has been done and measured, on a small scale:

- The [independent project](https://github.com/theiyobosa/functiongemma-tool-calling-finetuning) above used 6,977 examples
  with many different lists, mostly up to 5 actions, and one graphics card (RTX 4090). Fully right calls: 66% for actions
  seen in training, **68% for actions never seen**. So it does read new lists. But tuning hardly raised that (from 64%);
  the gain is in knowing when not to act.
- An [expense app](https://huggingface.co/programmersingh/hisaab-functiongemma) used 6,000 chats with changing names and lists: 36 to 64.9% on new wording and names.
- With a model ten times bigger, [the same idea](https://github.com/nikolasss4/smolcall) cut wrong actions on new
  tools from 71 to 3%. On requests that *nearly* fit a tool they rose from 33 to 53%. Near misses must be in the training.

**What tuning takes.** Google's recipe: 9,654 examples including its test set, about
[an hour on a rented A100](https://github.com/google-gemma/cookbook/tree/main/.archive/FunctionGemma). Others: 8 minutes on
a [laptop graphics card](https://huggingface.co/FirWeights/voice-davinci-functiongemma-270m), 23 minutes on
[a Mac](https://huggingface.co/llmstudiofr/kwenti-k-functiongemma-270m/blob/main/rapport.json). The computing costs a few
dollars at most (estimate). The real work is making and checking the examples.

**Tuning on each user's Mac** is not practical. It takes [25 to 30 examples an action](https://github.com/jageenshukla/functiongemma-finetuning-lora),
a training program inside the app, and a new run after every change.

**Misheard speech.** I found no test of it with and without mishearing. In NeuDecide's test on real spoken commands
with 10 actions, FunctionGemma after a good speech model picked the right action 25% of the time and was fully right 2%.
That test comes from a competitor.

**Speed on Apple Silicon:**

- Measured on an M3 Pro, for its twin Gemma 3 270M, 8-bit: [3,108 tokens a second read, 221 written](https://localaimaster.com/blog/apple-silicon-ai-buying-guide).
- Measured on an M2: [141 written](https://huggingface.co/smehtagarv/agenttune-functiongemma-270m-v2).
- Measured in a real Mac app with 5 actions: [91 to 165 ms an action](https://github.com/SEBK4C/jane-voice/blob/main/docs/PROGRESS.md) (which Mac is not said).
- An action takes about 29 tokens in the list and 14 in the answer ([same study](https://www.mdpi.com/2079-9292/15/14/3175)).

| M3 Pro, my estimate | List kept loaded | List read each time |
|---|---|---|
| 10 actions | 0.08 s | 0.2 s |
| 25 actions | 0.08 s | 0.3 s |

A base M1 is slower; I have no figure. Speed is not the problem.

**Loading and memory.** The Mac app above waited 9 s for its model server to be ready; an Android emulator took
[0.6 s](https://huggingface.co/soniqo/FunctionGemma-270M-LiteRT-LM) with a prepared cache. Memory is 551 MB on a phone
(Google). I found no memory figure for a Mac.

**What it adds to the 78 MB app.** Engine: candle or llama.cpp, a few MB each (estimate).

| | App in total, estimate |
|---|---|
| 242 MB file | about 325 MB |
| Cut to English by us | about 160 MB |
| Fixed phrases | about 78 MB |

**Who uses it for voice:**

- [Jane](https://github.com/SEBK4C/jane-voice/blob/main/docs/PROGRESS.md), a Mac voice assistant in Rust (August 2026). It
  heard "10 minutes" and set 60, so the code now checks every number. Adding one action "reshuffled" the other
  decisions. It is down to five simple actions; everything with free text goes to an online model.
- [Voice DaVinci](https://huggingface.co/FirWeights/voice-davinci-functiongemma-270m), voice video editing (December 2026): 196 of
  205 right, with two actions, tuned, by its author's own typed tests.
- [EDITH](https://github.com/prabindersinghh/edith-airpods) (iPhone) sends built-in features through plain rules and only the rest to its
  tuned version. It asks before anything leaves the phone.
- gibb.eri.sh: above.

I found no Mac dictation app that reports good results with it for actions the user makes.

**Does English only change the comparison?** It removes the language objection to all of them, and makes a FunctionGemma of
about 75 MB thinkable. It doesn't change the order:

| | Adds | New wording | Does nothing when it should | Gaps |
|---|---|---|---|---|
| Fixed phrases, matched by sound | under 1 MB | no | Best by design; similar matching never fired in 150 tries | one, taken as heard |
| TACT | 2.4 MB | yes | never measured | yes |
| Needle 3 | about 38 MB | yes | 70% (independent) | yes |
| NeuDecide | about 65 MB with its engine | yes | not measured; fires on noise | weak when open-ended |
| FunctionGemma as published | about 245 MB | yes | 72 to 80% | yes, but invents values |
| FunctionGemma tuned on many lists | about 80 MB if we cut it | yes | 96%, or 76% if something is missing | yes, must be checked |

The percentages come from different tests, so read them as rough.

## Recommendation

**Build first, without a model:**

1. A second key, held while speaking an action. Dictation stays exactly as it is.
2. Actions with one or more phrases and at most one gap: open an app, open a web page, run a Shortcut, insert a snippet.
   Sending to a service goes through a Shortcut, so the app itself still sends nothing.
3. While that key is held, listen in English only, whatever language is set for dictation, and pass the phrases and app names to the speech engine as words to listen for. It already does
   this for My Words. It should help; not measured.
4. Match exactly first, then by sound and spelling. If it is unsure, do nothing, show what was heard and offer to copy it.
   Never lose the words.
5. The pill names the action. Anything that sends or deletes asks for a second press.

Snippets inside dictation nearly exist already: a Replacement turns a phrase into other text.

**Expect:** under 1 MB, no noticeable delay, no extra memory worth mentioning. Accuracy is unknown until
tested; the pass marks below are goals, not predictions.

**If a model is wanted later:** try the small ones first: blink-8M for rewordings, then TACT, NeuDecide and Needle 3.
FunctionGemma comes last because of its size, and only tuned. Always behind the action key, after the phrases, and asking
before it acts.

**Main risks:**

- Few people may use it. The only direct evidence points that way, and macOS already offers something similar.
- People forget their phrases. Show the list in the pill while the key is held.
- Short phrases give the speech model little to go on, so they may be misheard more often.
- Text in a gap is unchecked. It must be escaped in web addresses and never run as a command.

## The experiment

Two or three days, more if we make our own examples to tune with. FunctionGemma is about 550 MB to download in the form that
the public tuning fits; the other models are about 110 MB together.

**Material.** 25 actions, 6 with a gap, including close pairs ("open Mail", "open Maps"). At least three speakers, English
only, with different accents.

- 200 spoken commands, worded as set up
- 100 worded freely
- 100 that match no action. Half are near misses: "don't open Mail", or an action that isn't set up
- 50 pieces of ordinary dictation, said with the action key held by mistake

Transcribe once with the app's own engine, set to English, then give the same text to each: phrases with sound matching,
the same plus blink-8M, TACT, Needle 3, FunctionGemma as published, and FunctionGemma with the
[public tuning for many lists](https://huggingface.co/theiyobosa/functiongemma-270m-when2call-finetuned), which needs no
training by us. NeuDecide gets the recordings. Run each with 5, 10 and 25 actions, and once more with typed text, to see
what mishearing costs.

Tune and cut FunctionGemma ourselves only if the public tuning comes within 10 points of the marks below, and no smaller
model passes.

**Pass marks:**

| Question | Pass |
|---|---|
| Is matching good enough to ship? | At least 95% right as set up, at most 1% wrong actions, at least 95% of the no-match set ignored |
| Is a model worth adding? | At least 20 points more right on free wording, at most 2% wrong actions, at least 95% of the no-match set ignored, with 10 actions; at most 0.15 s added on a base M1; at most 40 MB in the app, or 100 MB as an optional download |
| Does anyone want it? | After two weeks of real use, actions on most working days. If not, take it out |

If a trigger inside dictation is ever wanted, also run 1,000 ordinary dictated sentences. It must fire on none, which
shows with 95% confidence that the true rate is below 0.3%.

## Not confirmed

- Speed of any of these models on a base M1; memory and load time of FunctionGemma on any Mac.
- FunctionGemma cut to English: its size here is an estimate, and its accuracy is unknown.
- How FunctionGemma does with misheard speech, or with long lists after tuning on many lists.
- NeuDecide's accuracy, from anyone but its maker.
- How often any of them fires on ordinary dictation. Nobody seems to have published this.
- The size each engine would really add to this app.
- Needle 3's smaller versions: the 8 MB one scores 11.7 on Mobile Actions untuned (maker), so size and accuracy claims
  don't belong to the same file.
- Falcon's tool-calling score, and the languages marked "not checked".
