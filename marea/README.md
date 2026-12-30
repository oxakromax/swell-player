# Marea

A second interface for Swell, drawn with [GPUI](https://gpui.rs): the cover is
a sun that sets as the song goes by. The GTK app stays as it is and remains
the one that is packaged, until Marea can do everything it does.

## What it shares with Swell

Everything below the interface. `src/main.rs` includes the app's own files
(`../src/api.rs`, `playback/`, `tidal/`, `library.rs`…) by path, unmodified, so
the session, the cache, the settings, the queue, the media keys, the tray and
the playback engine are the same, and a fix in one is a fix in both.

Those files name a few things of GTK: GLib, GIO and the application.
`toolkit/` gives them the real GLib and GIO, and a stand-in for the rest.
GPUI runs the window's thread, so `src/glue.rs` gives GLib its turn when it has
something to do; nothing polls.

It is a separate crate with its own lock file: Swell's build does not know
about GPUI.

## The idea

- **The cover inks the window.** Its colours become the paper, the sea, the
  text and the part of the song already played (`src/palette.rs`). Text
  colours are adjusted until they reach a 7:1 contrast.
- **The cover is the sun.** It goes down as the song advances and sets on the
  last note; the next one rises in its own colours. The sea mirrors it. If the
  album has an animated cover, that is what shines (`src/video.rs`).
- **The song is a wave.** Its loudness is the seek bar. TIDAL does not give it,
  so each song is decoded once in the background, in its smallest version, and
  some ten thousand bytes are kept (`src/wave.rs`). Until then its wave stays
  flat: nothing is made up. Where the song beats is kept too: each beat lifts
  the water at the playhead and runs away from there.
- **The tide is the navigation.** Low tide shows the list, high tide the
  song, and in the lyrics the lines to come are still under water.
- **Pausing calms the sea**, and a calm sea draws no frames. Neither does a window
  that nobody can see: it lets its pictures go and only the music stays.
- **The title is set as large as it fits**, so long ones wrap whole.

## Running it

```sh
cd marea && cargo run --release
```

On Arch it needs `libxkbcommon`, `wayland`, a Vulkan driver and the GStreamer
plugins that Swell already uses, plus an H.264 decoder for animated covers
(`gst-libav` or a hardware one).

`marea/install.sh` puts the program, its menu entry and its icon in `~/.local`.

It opens the session saved by Swell, or signs in by itself. Only one of the two
can be open at a time: they share the queue and the media keys.

| Key | |
| --- | --- |
| Space | play or pause |
| ← → | seek 5 seconds |
| ↑ ↓, M | volume, mute |
| N, P | next, previous |
| S, R, L | shuffle, repeat, favourite |
| 1, 2, 3 | collection, playing, lyrics |
| /, Ctrl+F | search |
| A, T | album and artist of the song |
| Esc, Backspace, Alt+← | back |
| C | the collection |
| Q | show or hide the queue |
| F9 | show or hide the sidebar, where it is not always in sight |
| H, E | home, explore |
| F10 | main menu |
| Ctrl+, and Ctrl+? | preferences, keyboard shortcuts |
| Shift+F10, Menu | what can be done with the song |
| Ctrl+Z | undo what was just removed |
| Ctrl+W, Ctrl+Q | close the window, quit |
| F | frames a second |

A right click on a song, an album or a playlist, or its … button, opens what can
be done with it: play it next, queue it, add it to a playlist. Songs of the queue
and of your own playlists can also be dragged to another place or removed, and any
song can be dragged to the queue or to one of your playlists in the sidebar.

The sidebar (`src/side.rs`) stays beside the list in a window wide enough, and
opens over everything else from the button at the top left. The queue opens from
the last button of the controls, whatever is in sight; it is a second list
(`src/songs.rs`) that never leaves its page.

Pressing the title or an artist's name opens the album or the artist. Going
back leaves each page where it was. A TIDAL link can be pasted in the search.

The wheel moves the lyrics, and changes the volume over the controls.

`MAREA_MODE` (`list`, `playing`, `lyrics`), `MAREA_METER`, `MAREA_W` and
`MAREA_H` choose how it starts. Swell's own `SWELL_PLAY` works too.

## Still only in the GTK app

Small things: looking for updates (which is about the packaged app), telling your
own playlists from the ones you follow, how long ago each recent song was played
and who provides the lyrics. In a narrow window the buttons to filter and sort a
list have no room.

## Pages

The list is a stack of pages (`src/songs.rs`), each with its rows, its own
request and its scroll. `src/lists.rs` says what is on each one; long lists are
asked for as they are scrolled. The search uses the app's own
`search_data.rs`, recent searches included.

A playlist is edited on a draft (`src/songs/edit.rs`): the change shows at once and
is sent in order, each to the version of the playlist it was made on, with the
app's own `playlist_data.rs`. If TIDAL refuses it, it is taken back and the list
is loaded again. `src/menu.rs` is the menu and its forms, `src/playlists.rs` what
is asked about whole playlists.

Everything that is neither music nor a list is a topic of `src/panel.rs`: the main
menu, the preferences, credits and texts, and signing in. What is ordered or
filtered is worked out in `src/order.rs`.

When the window is closed with "Run in Background" on, `src/house.rs` keeps the
music, the tray and the media keys, and opens a new window when asked.

GPUI has no text field, so `src/field.rs` is one: a single line, with
selection, clipboard and input methods.

## Tests

```sh
cargo test -- --skip every_string_is_translated
```

The tests of the shared files run here too. The one skipped reads the sources
of the app to look for untranslated text, so it only makes sense there. Marea
uses texts that the app already has, so it needs no translations of its own.

## How it draws

GPUI has no custom shaders, so everything is built from what it draws fast on
every platform: textured and rounded rectangles.

- The water of a cover is computed once, on a background thread and before the
  song needs it, into two textures (`src/water.rs`). Each frame only slides
  them, row by row, with the perspective of a sea (`src/sea.rs`). The mirrored
  sun is cut into the same rows.
- Rows that do not overlap share one layer, so each pass is one batch.
- Texts, list and controls are cached views (`src/views.rs`, `src/songs.rs`)
  that are laid out again only when what they show changes, not when the sea
  moves. Only the rows in sight exist.
- The lines carved in the wave are one filled shape. Traced strokes cost far
  more.
- The sea runs at up to 60 frames a second and goes to the screen's own rate
  while something is being dragged or changing, or the lyrics move to the next
  line. On faster screens it waits on a timer: a refresh asked for and not
  drawn in makes GPUI wait 16.7 ms more on Wayland.

## Licences

The code is GPL-3.0-or-later, like Swell. The fonts are Dela Gothic One and
Zen Kaku Gothic New, under the SIL Open Font License (`assets/fonts`).
