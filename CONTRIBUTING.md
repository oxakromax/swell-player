# Contributing to Swell

Thanks for helping! Bug reports, fixes, translations and ideas are all
welcome. For anything bigger than a small fix, please open an issue first
so we can agree on the approach before you spend time on it.

By contributing you agree that your work is released under the project's
license, GPL-3.0-or-later (see [COPYING](COPYING)), and you agree to follow
the [Code of Conduct](CODE_OF_CONDUCT.md).

## Building

Install the dependencies listed in the README's
[From source](README.md#from-source) section (Rust ≥ 1.96, a C
compiler, CMake, GStreamer with the base and good plugins and SQLite),
then:

```bash
cargo run --release
```

A debug build works too, but drawing and image decoding are much slower
in it. `make` builds exactly what packages ship
(`cargo build --release --locked`), and `make check` validates the desktop
file and metainfo.

You need a TIDAL subscription to sign in. The session is stored in your
keyring and shared by every build you run.

## Before sending a change

```bash
cargo fmt --all
cargo clippy --release --all-targets   # no new warnings
cargo test --release
po/update-pot                          # if you added or changed UI strings
po/apply-data-translations --check     # if you changed data/ or po/data/
```

The tests include `every_string_is_translated` (in `src/i18n.rs`), which
fails when a `tr("…")` string is missing from a complete catalogue: add it
to `po/es.po` and the other catalogues (`msgmerge`, see
[docs/translating.md](docs/translating.md#updating-after-the-code-changes)),
translated if you speak the language, or ask in the pull request and
someone will. If you change the desktop file's or the metainfo's English
texts, also update the keys in `po/data/*.json` and run
`po/apply-data-translations`.

## Code guidelines

[docs/architecture.md](docs/architecture.md) describes the modules. In
short:

- **Never block the main thread.** Network, disk, keyring and image
  decoding go through `runtime::spawn(async move { … }).await` from a
  `cx.spawn` task.
- **Draw only what changes.** A paused song and a hidden window draw
  nothing; lists build only the rows in sight. See
  [How it draws](marea/README.md#how-it-draws).
- Hold entities weakly from tasks that can outlive them.
- After acting on the player from the window, call `glue::poke()`: GLib
  is not woken by its own thread.
- Every icon-only button has a tooltip, a role and an accessible label.
- Every user-visible string goes through `tr("…")` or
  `trn("…", "…", n)`, with named placeholders (`{name}`) replaced after
  translating.
- Match the surrounding style: doc comments on modules and non-obvious
  items, no noise comments. Prefer no new crates; if one is needed, use its
  latest stable version.
- The interface is described in [marea/README.md](marea/README.md).
- `src/` is shared with the GTK interface (`gtk/`), which CI also builds:
  `cargo check -p swell-player-gtk` tells if a change there broke it (it
  needs GTK ≥ 4.20 and libadwaita ≥ 1.8).
- Don't copy code from other TIDAL clients or libraries (High Tide,
  tidalapi…); knowledge of the protocol is fine.

## Debugging aids

Run with `RUST_LOG=swell_player=debug` for detailed logs (the default level
is `warn`).

These environment variables are inert unless set. `SWELL_PLAY` doesn't
overwrite your saved queue.

| Variable | Effect |
|---|---|
| `SWELL_PLAY=<track id>[@<seconds>]` | Plays a track at startup (`restore` restores the saved queue). |
| `MAREA_MODE=list\|playing\|lyrics` | Starts in that view. |
| `MAREA_W=<px>`, `MAREA_H=<px>` | The window's size. |
| `MAREA_METER=1` | Shows the frames drawn each second (also the F key). |
| `SWELL_DEBUG_STREAM_FAIL=<n>[@<skip>]` | Makes `n` stream lookups fail as if the network were down. |
| `SWELL_DEBUG_ENGINE_FAIL=<at>[@<status>]` | Simulates a playback network error (see `src/playback/mod.rs`). |
| `SWELL_DEBUG_SKIP=<seconds>[x<count>]` | Skips to the next track every `seconds` of playback; with debug logs, "first audio … ms" says how fast each start was. |
| `SWELL_NO_PROXY=1` | Streams straight from TIDAL, without the local proxy (and so without prefetched audio). |
| `SWELL_PREFETCH_BUDGET_MB=<n>` | Caps the prefetched audio in memory at `n` MB (at most 64; 32 with the audio cache on disk), to watch eviction. |
| `SWELL_AUDIO_CACHE_MB=<n>` | Caps the audio cache on disk at `n` MB instead of the `audio_cache_mb` setting; `0` turns it off (and empties it). Point `XDG_CACHE_HOME` at a scratch directory to keep your own. |

Useful ids: album `529955456`, artist `17275`, track `529955457`.

The GTK interface has more of them, for opening a page or taking a
picture of itself: see `src/ui/debug.rs`.

### Screenshots

The ones in `docs/screenshots/` show invented music at 1280×800 (and
420×800 for the narrow one), at a scale of 1.5. Pass new ones through a
PNG optimiser and keep each under 500 KB.

## Commits and pull requests

- One logical change per commit. The subject is a short sentence in the
  imperative, without a prefix or a trailing period ("Keep list rows when
  filtering", "Play through the output device chosen in Preferences"); the
  body, if any, says why.
- Keep pull requests focused, and describe how you tested them; for
  interface changes, include a screenshot.
- Update [CHANGELOG.md](CHANGELOG.md) under **Unreleased** for changes
  users will notice.

## Translations

See [docs/translating.md](docs/translating.md). Translators don't need to
build Swell to start: copy `po/swell.pot`, translate it, and open a pull
request.

## Reporting bugs and security issues

Use the [issue tracker](https://github.com/oxakromax/swell-player/issues)
for bugs and feature requests. Report security problems privately as
described in [SECURITY.md](SECURITY.md).
