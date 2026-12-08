# symphonia-format-riff 0.6.1, patched

A copy of [symphonia-format-riff 0.6.1](https://crates.io/crates/symphonia-format-riff)
from crates.io (part of [Symphonia](https://github.com/pdeljanov/Symphonia)), used
through `[patch.crates-io]` in Undavi's `Cargo.toml`.

Symphonia is under the Mozilla Public License 2.0 (`LICENSE`), © 2019-2026 The Project
Symphonia Developers. The changed file stays under it, and its source is here.

## The change

`src/wave/mod.rs`, `WavReader::try_new`: the reader reads a WAV file's `LIST`/`INFO`
chunks (title, artist, album, …) into a metadata log, then makes the reader with a new
log instead (the tags read before the file, from the format options), so a WAV song's
tags never reached Undavi and it showed the file's name. The patch makes the reader with
the log it read into, which starts from the tags read before the file, as the AIFF
reader in the same crate does.

Drop this copy (and the `[patch.crates-io]` entry) once a Symphonia release fixes it.

`Cargo.toml` also allows `dead_code`: with only the WAV reader built (Undavi doesn't
enable `aiff`), some helpers the AIFF reader uses go unused, and a path dependency's
warnings aren't hidden the way a crates.io one's are.
