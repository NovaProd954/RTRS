# IslandSub
Offline live subtitles in a Dynamic Island overlay. STT: Moonshine Voice (`ai.moonshine:moonshine-voice:0.1.6`) fed with captured device audio via `Transcriber.addAudio` — EN (Medium Streaming, 245M) or FIL (Tagalog Tiny Streaming, 34M). EN text is translated en→tl by a Rust Marian (`opus-mt-en-tl`) ONNX translator.
ORT: Moonshine ships its own minimal `libonnxruntime.so` (ORT-format models only); the translator uses a separate stock ORT 1.22 copy renamed to `libonnxruntime_mt.so` (SONAME patched in CI) so the two never clash.
CI (`.github/workflows/build.yml`) exports/quantizes the translator to release `models-v2` (reusing `models-v1` mt_* files when present), builds Rust via cargo-ndk, builds the APK.
Translator models download on first use from that release (repo must be public), or copy the 3 `mt_*` files into `Android/data/app.dynisland/files/models/`. Moonshine models download via the library's own downloader.
