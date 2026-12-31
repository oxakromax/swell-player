# Marea

Swell's interface, drawn with [GPUI](https://gpui.rs): the cover is a sun that
sets as the song goes by. This is what the `swell-player` program builds and
what every package ships. The previous interface, in GTK, stays in the
repository as another crate, [`gtk/`](../gtk), and is not packaged.

## What it is built on

Everything below the interface is in the repository's `src/`. `marea/src/main.rs`
includes those files (`../src/api.rs`, `playback/`, `tidal/`, `library.rs`…) by
path, and so does the GTK interface: the session, the cache, the settings, the
queue, the media keys, the tray and the playback engine are the same, and a fix
in one is a fix in both.

Those files name a few things of GTK: GLib, GIO and the application.
`toolkit/` gives them the real GLib and GIO, and a stand-in for the rest.
GPUI runs the window's thread, so `src/glue.rs` gives GLib its turn when it has
something to do; nothing polls.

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
- **The window has no bar apart** (`src/frame.rs`). The top of the sky has its
  buttons and moves it, as do the empty parts of the header. macOS draws its own
  three buttons there. On X11 without a compositor, the system's bar stays.
- **Pausing calms the sea**, and a calm sea draws no frames. Neither does a window
  that nobody can see: it lets its pictures go and only the music stays.
- **The title is set as large as it fits**, so long ones wrap whole.

## Running it

```sh
cargo run --release
```

It runs on Linux (Wayland and X11), Windows and macOS. The README's
[From source](../README.md#from-source) section lists what the build needs;
animated covers also need an H.264 decoder in GStreamer (`gst-libav` or a
hardware one). Without one, the still cover shows.

It and the GTK interface cannot be open at the same time: they share the
session, the queue and the media keys.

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

## What the GTK interface did and this one does not

Small things: telling your own playlists from the ones you follow, how long ago each recent song was played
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

Swell runs as two processes of the same program:

- The player (`src/service.rs`) is the one that is started. It has the music,
  the queue, the tray, the media keys, the session and the settings, and
  nothing that draws. It is the only one that renews the session's tokens.
- The window (`src/house.rs`, started with `--window`) has the pages and the
  graphics. `src/remote.rs` stands there for the playback: it answers from
  what the player last told, and passes on what is asked of it.

They talk in lines of JSON over the window's standard input and output
(`src/link.rs`). When the window is closed with "Run in Background" on, its
process ends, and with it goes all the memory of the interface and of the
graphics driver, which no driver gives back while its process lives. Asked for
again, the player starts another, which waits for the cover of what plays so
that it opens as it was left. If the window crashes, the music goes on.

On macOS both sides share one process (as with `SWELL_TOGETHER=1` elsewhere,
to try it), because there the Dock's icon, the menu bar and the links belong to
the application that has the window. Closing the window frees less there.

GPUI has no text field, so `src/field.rs` is one: a single line, with
selection, clipboard and input methods.

## Tests

```sh
cargo test
```

The tests of the files shared through `src/` run here too.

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
