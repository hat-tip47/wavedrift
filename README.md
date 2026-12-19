# Wavedrift

A wave-scanning synth plugin (CLAP and VST3) for Linux. Two oscillators drift
through a sound, either a built-in source or your own sample, reading tiny
pieces of it as they go. It's made for pads, soundscapes, basses, leads and
keys.

## Download

Linux builds (CLAP and VST3) are on the [Releases page](../../releases).
**Windows versions coming soon.**

## Features

- **Sources**: five built-in sounds (Vowels, Glass, Swarm, Noise Wash, Grit), or
  load your own WAV.
- **Two scanning oscillators**, each in one of two modes:
  - **Tone**: reads the sound as a pitched waveform.
  - **Scratch**: moves through the sound like a record.
- **Read shapes**: Smooth, Forward or Back & Forth. You can also set the number
  of read heads, spray, jitter, drift, ring modulation and feedback.
- **Scan modes**:
  - **Glide**: each note scans from a start position to a target.
  - **Scan Points**: the sound is split into 2–32 points, and you jump between
    them with the dial. You can move between points by hand, randomly or in
    sequence (both in time with the song), or have the key you play pick the
    point.
- **Filter**: 2-, 4- or 8-pole, with its own envelope.
- **Voices**: polyphonic (16 voices) or mono with glide.
- **Effects**: drive with a tone control, flanger, tempo-synced delay with
  ping-pong, and reverb.
- **Presets**: 8 slots. Click a numbered button to switch slots, and the sound
  morphs smoothly over the Morph Time.

## Building

Requires Rust (stable).

```sh
cargo xtask bundle wavedrift --release
./install.sh
```

`install.sh` copies the CLAP and VST3 bundles into `~/.clap` and `~/.vst3`. It
swaps the files in with a rename, so it's safe to run while a host has the old
version loaded. Restart the host, or re-add the plugin, to pick up the new one.

Run the tests with:

```sh
cargo test --release --lib -- --test-threads=1
```

Set `WD_RENDER=<folder>` to also write the test renders as WAV files you can
listen to.

### Flatpak hosts

The plugin is built to load inside the Flatpak version of Bitwig Studio:

- `src/compat.rs` provides a few maths functions missing from the sandbox's older glibc.
- The file picker uses the desktop portal (via `rfd`), not GTK.

## Built with

- [nih-plug](https://github.com/robbert-vdh/nih-plug) and nih_plug_egui
- [rfd](https://github.com/PolyMeilex/rfd) for the file picker

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
