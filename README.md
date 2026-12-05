# IslandSub
Offline EN→FIL live subtitles in a Dynamic Island overlay. Rust core (streaming Zipformer transducer STT + Marian MT, one shared ONNX Runtime) + thin Kotlin shell.
CI (`.github/workflows/build.yml`) exports/quantizes models to release `models-v1`, builds Rust via cargo-ndk, builds the APK.
Models are downloaded on first launch from that release (repo must be public), or copy the 4 files into `Android/data/app.dynisland/files/models/`.
