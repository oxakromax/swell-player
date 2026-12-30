# Marea in Blood

A visual proof of concept: the "now playing" screen of [`../marea`](../marea) (GPUI), drawn again in
[Blood](https://github.com/anomalyco/blood) 0.0.27, the language by the makers of OpenCode. It is not
part of the Swell crate and plays no sound: songs, covers, lyrics and loudness are invented.

The cover is the sun. It goes down as the song goes by, sets when the song changes, and the next
one rises with its own colours. The song's loudness is the wave at the bottom, which is also the
seek bar.

## How it draws

Blood's `ui` has no custom shaders and, on Linux, no blur or live textures. So `src/sea.blood`
computes every pixel of the sky, the sun and its reflection on the CPU, a few rows per task, and
uploads the result each frame with `Window.replace_image`. `ui` draws text and controls on top.

| File | What it holds |
| --- | --- |
| `src/sea.blood` | the picture, pixel by pixel |
| `src/palette.blood` | six inks taken from the cover, with contrast guaranteed |
| `src/app.blood` | state, springs, song changes |
| `src/view.blood` | text, list, lyrics, controls |
| `src/main.blood` | the window loop, filming and timing |

## Run it

You need Blood 0.0.27, Clang 19, a Vulkan driver, the development packages that
[`ui` lists](https://github.com/anomalyco/blood/tree/main/pkg/ui), and wgpu-native v29 **in
`/usr/local`**: in 0.0.27 a project outside Blood's own repository refuses headers from any other
folder. Then point `BLOOD_CC` at an executable called `wgpu-clang`:

```sh
#!/bin/sh
exec clang-19 -DUI_LINUX_HAS_WGPU=1 -L/usr/local/lib "$@"
```

```sh
export BLOOD_CC=/usr/local/bin/wgpu-clang
blood build -o marea && ./marea     # from this folder: covers and fonts come from ../marea/assets
blood test
```

Keys: space, left and right (5 s), `n`, `p`, and `1` `2` `3` for the views. Pass the pointer over
the water.

Switches: `--lista`, `--sonando`, `--letra`, `--song 3`, `--at 60`, `--paused`, `--detail 0.5`
(fewer pixels for a slow computer), `--count` (frames per second), `--bench 100` (time per frame).
