# Marea

A visual proof of concept of a [GPUI](https://gpui.rs) interface for Swell.
It is not wired to TIDAL and makes no sound: the songs, covers, lyrics and
loudness curves are invented. It is a separate crate with its own lock file,
so it changes nothing in Swell's build.

## The idea

- **The cover inks the window.** Its colours become the paper, the sea, the
  text and the part of the song already played (`src/palette.rs`). Text
  colours are adjusted until they reach a 7:1 contrast.
- **The cover is the sun.** It goes down as the song advances and sets on the
  last note; the next one rises in its own colours. The sea mirrors it.
- **The song is a wave.** Its loudness is the seek bar.
- **The tide is the navigation.** Low tide shows the list, high tide the
  song, and in the lyrics the lines to come are still under water.
- **Pausing calms the sea**, and a calm sea draws no frames.
- **The title is set as large as it fits**, so long ones wrap whole.

## How it draws

GPUI has no custom shaders, so everything is built from what it draws fast on
every platform: textured and rounded rectangles.

- The water of a cover is computed once, on a background thread and before the
  song needs it, into two textures (`src/water.rs`). Each frame only slides
  them, row by row, with the perspective of a sea (`src/sea.rs`). The mirrored
  sun is cut into the same rows.
- Rows that do not overlap share one layer, so each pass is one batch.
- Texts, list and controls are cached views (`src/views.rs`) that are laid out
  again only when what they show changes, not when the sea moves.
- The lines carved in the wave are one filled shape. Traced strokes cost far
  more.
- The sea runs at up to 60 frames a second and goes to the screen's own rate
  while something is being dragged or changing.

F shows the frames a second.

## Running it

```sh
cargo run --release                     # with the invented covers
cargo run --release -- ~/Pictures/covers  # with yours (PNG or JPEG)
```

Space pauses, ← and → seek, N and P change song, 1, 2 and 3 change view.
On Arch it needs `libxkbcommon`, `wayland` and a Vulkan driver.

`MAREA_MODE` (`list`, `playing`, `lyrics`), `MAREA_SONG`, `MAREA_AT`,
`MAREA_PAUSED`, `MAREA_METER`, `MAREA_W` and `MAREA_H` choose where it starts, and
`MAREA_PACE` how fast time runs, for
screenshots.

## Licences

The code is GPL-3.0-or-later, like Swell. The fonts are Dela Gothic One and
Zen Kaku Gothic New, under the SIL Open Font License (`assets/fonts`).
