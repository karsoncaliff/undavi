# Settings

## Where they live

One JSON file, `undavi/settings.json`, in the platform's config folder:

| Platform | Path |
|---|---|
| Linux | `$XDG_CONFIG_HOME/undavi/settings.json`, usually `~/.config/undavi/settings.json` |
| Windows | `%APPDATA%\undavi\settings.json` |
| macOS | `~/Library/Application Support/undavi/settings.json` |

The [`dirs`](https://crates.io/crates/dirs) crate picks the folder
(`settings::config_path`). The user's presets and preset groups are files of their
own in the `presets` folder next to it (see [The presets folder](#the-presets-folder)).

If there's no file yet but Muvijo (Undavi's old name) left one in
`muvijo/settings.json`, that one is read once; the next save writes the new
location.

To reset everything, quit Undavi and delete the file (and the `presets` folder, for
the presets too).

## Format

```json
{
  "version": 5,
  "sections": {
    "sound": {
      "settings": { "sensitivity": 72, "spread": 40, "...": "..." },
      "presets": ["Quiet room"],
      "selected": { "built_in": "Balanced" }
    },
    "visualizer": {
      "settings": {
        "shader": "bars",
        "values": { "bars": { "bar_count": 60, "mirror": "Both" }, "wave": { "bar_width": 4 } }
      },
      "presets": ["Night", "Club"],
      "selected": { "yours": "Night" }
    },
    "colors": { "settings": { "palette": "undavi", "accent": "sky", "...": "..." }, "...": "..." },
    "background": {
      "settings": {
        "shader": "album-art",
        "values": { "album-art": { "blur": 40, "pulse": true } },
        "dim_pct": 70,
        "...": "..."
      },
      "...": "..."
    },
    "now_playing": { "settings": { "mode": "header", "...": "..." }, "...": "..." },
    "playback": { "settings": { "style": "card", "curve_height": 8, "...": "..." }, "...": "..." },
    "lyrics": { "settings": { "show": true, "...": "..." }, "...": "..." },
    "controls": {
      "settings": { "shortcuts": { "mute": ["m"], "next": ["ctrl+ArrowRight"] }, "...": "..." },
      "...": "..."
    },
    "general": { "settings": { "auto_hide": true, "...": "..." }, "...": "..." },
    "groups": ["Night drive"]
  },
  "source": { "kind": "app", "id": "spotify", "label": "Spotify" },
  "updates": { "check": true, "auto_install": false, "unstable": false },
  "monitor": { "signal": true, "spectrum": true, "beats": true, "performance": true },
  "favorites": ["sound.sensitivity", "visualizer:glow"]
}
```

- Field names are the Rust field names; enum values are `snake_case`
  (`"album_art"`, `"mid_side"`). The API docs for `TuningSettings`,
  `VisualSettings`, `ColorSettings`, `BackgroundSettings`, `NowPlayingSettings`,
  `PlaybackSettings`, `LyricsSettings`, `ControlSettings` and `GeneralSettings` list every
  field with its range.
- Each of `sections` (but `groups`) is a section of the settings window: its current
  `settings`, the user's `presets` by name, in their order, and the preset in use
  (`selected`: a built-in or one of the user's, by its name). The presets themselves
  are files (see [The presets folder](#the-presets-folder)); one whose file can't be
  written is kept here whole instead, as `{ "name", "settings", "complete", "songs" }`. The
  built-in presets are in `src/settings/presets.rs`; the first one of a section is its
  defaults.
- `groups` are the user's preset groups by name, in their order: files too (one
  whose file can't be written is kept here as `{ "name", "presets", "songs" }`).
- In `playback`, what's `null` (or left out) is up to the bar's style:
  `PlaybackSettings::look` has what that comes to.
- `shortcuts` (in `controls`) has only the ones that were changed, by the action's name
  (`Action::id`): up to two keys each, a character or a key's name, after what's held
  down with it (`ctrl+`, `alt+`, `shift+`). No keys is no shortcut. Unknown actions and
  keys are skipped.
- `favorites` are the starred settings, in the order they were starred: a section and a
  field (`sound.sensitivity`; the first one, for a setting of two), a section and a
  shader's setting (`visualizer:glow`, for whichever visualizer has it), a section, a
  shader effect and its setting (`background:particles:amount`), or an update switch
  (`updates.check`). Ones that don't exist are skipped.
- `source` is the audio source picked last (left out for System Audio). A device
  that's gone falls back to System Audio at startup; an app that isn't playing is
  waited for.
- `updates` holds the General section's update switches: `check` looks for a new
  release on startup, `auto_install` installs it without asking, and `unstable` counts
  pre-releases too (see [packaging.md](packaging.md#updates)).
- The visualizer's and the background's `shader` name the visualizer and the
  background: a built-in (`bars`, `radial`, `wave`; `solid`, `album-art`,
  `ambient`) or a file in the `shaders` folder next to `settings.json`, without
  `.wgsl`. See [shaders.md](shaders.md).
- Their `effects` are the shader effects over them, in the order they're applied:
  `{ "name": "particles", "on": true }`, the name of a file in the `shaders` folder.
  An effect that's gone stays in the list (and is left out) until it's removed.
- Their `values` hold each shader's (and effect's) own
  settings, by shader and then by setting id, as the shader declares them:
  numbers, `true`/`false`, a choice's label (`"Up/down"`), or a color as
  `"#rrggbb"`. Only changed settings are stored; anything missing or out of
  range is the shader's default. Values of a shader that isn't picked are kept,
  so switching back brings them back. A preset stores its effects, and the values of
  the shader it picks and of those effects; loading it leaves the other shaders'
  alone.
- Everything else (the colors, and the background's Dim, color effects, vignette
  and grain) is the same for every shader.
- "Always on top" is never part of a preset: it's about the window, not the look.
- `monitor` holds which parts the signal monitor shows. Whether it's on isn't saved.
- Any field can be left out; it gets its default.

## The presets folder

Each of the user's presets is `presets/<section>/<name>.usp` (an Undavi section
preset), and each preset group `presets/groups/<name>.ugp` (an Undavi group preset),
next to `settings.json`. The file's name is the name in the menu, so it's kept to
what a file name can have (`/`, `:`, `?` and the like become `-`), and it's one of a
kind in its section, whatever the case. **Open folder** on the Presets page (under
Sharing) opens it.

A preset's file is JSON:

```json
{
  "version": 1,
  "section": "visualizer",
  "settings": { "values": { "bars": { "glow": true, "glow_strength": 80 } } }
}
```

- `section` says which section it's for, so the folder it's in doesn't matter. A
  `.usp` file without one isn't a preset.
- `settings` is shaped like the section's `settings` above, with only what the preset
  holds: loading it changes those and leaves everything else. Presets saved with
  **Choose what to save** hold what was checked: a field (a range is two), a shader's
  or an effect's setting (under `values`, by the shader it's for), a shortcut (under
  `shortcuts`), or the list of effects.
- `"complete": true` marks a preset of every setting of its section (one saved with
  **Save as new preset**, or from before presets were files): then what its `values`
  (or `shortcuts`) leave out is at the default, as in a built-in preset. "Always on
  top" is never part of a preset.
- `songs` (when there are any) are the songs it's for, each
  `{ "title", "artist", "album" }` the way the music player names them: see
  [Presets for songs](#presets-for-songs).
- `version` is this format's (`settings::folder::VERSION`).

A group's file is a zip, with the group in `group.json`:

```json
{
  "version": 1,
  "presets": {
    "visualizer": { "yours": "Night", "changes": { "values": { "bars": { "glow": false } } } },
    "colors": { "built_in": "Ember" }
  }
}
```

Each section in it has its preset, by name, and what the group changes on top of
it (`changes`, shaped like a preset's `settings`): what was different from the preset
when the group was made. Loading the group loads each preset, then its changes; so a
change to one of the presets shows in every group that has it. A preset that isn't
there (deleted, or a group someone sent without it) is left out of the group. A group
has `songs` too, like a preset.

### Presets for songs

A preset or a group can be for songs: **Use for** under its pencil adds the song
that's playing. A song is its title, artist and album, whatever the case and the
spaces around them. When one starts, the first group that's for it is loaded, then the
first preset of each section that's for it, on top (`settings::Sections::for_song`).
When the next song starts (or none plays), each section they changed goes back to how
it was before them, unless it was changed since by the user (`app::songs`; what Undavi
changes by itself, like the sensitivity auto-gain sets, doesn't count). While the
settings window is open, songs leave the settings as they are. `settings.json` never
has a song's presets as the ones in use: what's saved is how those sections were
before them.

In the presets folder, a group's file holds only the group; its presets are `.usp`
files of their own. One that's shared holds the user's presets it has too, as
`<section>/<name>.usp` (the folders only keep two sections' presets of one name
apart), and the user's shaders they and its changes name, as `shaders/<name>.wgsl`. A
shared preset's file has the user's shaders it names in it, as
`"shaders": { "<name>": "<its code>" }`. Put in the folder by hand, either has those
taken out into files of their own (as when it's dropped on the window, below), and is
then rewritten with only its preset or group.

A preset or group file can go anywhere in the folder, in folders of its own too
(`presets/colors/catppuccin/Mocha.usp`; up to 8 deep, and not in hidden folders,
whose names start with `.`): what it is, is in it. Undavi looks at the folder once a
second, so a file added, changed or deleted by hand shows up in the menus by itself.
Other files are left alone (so are `.usp` and `.ugp` files that can't be read). Undavi
only deletes the files of presets and groups that are deleted in it, and renames a
file along with its preset (in the folder it's in). Two presets of a section with one
name (in two folders, say) can't both keep it: the second gets a number after it, and
its file is renamed.

### Sharing presets

**Export to share**, under the pencil of one of the user's presets or groups, puts
it in a file named for it (`Mocha.usp`, or `Mocha 2.usp` if that's taken) in the
Downloads folder (the home folder, without one), and shows it in the file manager.
A group's `.ugp` has the user's presets in it too (not the built-in ones: everyone has
those). Either has the user's shaders in it that it names (`settings::share`): the
visualizer or background shader it picks, its shader effects, the shaders it has
settings for, and a custom warp a background's settings pick. Without them, someone
who doesn't have those files would get Bars (or Album art) instead.

A `.usp` or `.ugp` file dropped on the window, or opened (double-clicked: installing
Undavi makes it the program for both), is added (`settings::share`); the Presets page
then shows what it came to, under Sharing. Opened while Undavi runs, it goes to the
Undavi that's running, which comes to the front. A preset goes into its section's
folder, a group into `groups`, named for its file.

- One that's already there, with the same name and settings (or that name with a
  number after it), isn't added again; so dropping a file twice adds nothing.
- One whose name is taken gets a number after it ("Mocha 2"), and a group that came
  with it points to it by that name.
- Its shaders go into the shaders folder (next to the presets folder), unless they're
  there already, with the same code (in any folder in it, whatever the line endings).
  One whose name another shader has gets a number after it (`wave-2.wgsl`), and the
  presets and group that came with it use that name.
- Inside a `.ugp`, files that are hidden, or in hidden folders or macOS's `__MACOSX`,
  are left out. It can be stored or deflated (what zip tools make); one that's
  encrypted, bigger than 32 MB, or zip64 isn't read, and neither is a file in it bigger
  than 1 MB. Names that aren't UTF-8 are read as code page 437. (Undavi reads and
  writes zips itself, in `zip.rs`.)

winit, which Undavi's windows come from, doesn't take dropped files from Wayland
yet, so on most Linux desktops a file has to be opened or put in the presets folder
instead (the Presets page says so there).

**Cancel** puts the settings back, not the presets: those are files, saved as
they're saved, renamed or deleted.

## Saving

Changes are written within a second (or at once when a preset is saved; and not
while a preset's or group's name is being typed, since it's its file's name),
through a temporary file that's renamed into place, so a crash can't
leave a half-written file. The presets' files are written first: one that can't be
written stays in `settings.json`. Unit tests never save (`cfg!(test)`); integration
tests must not call `settings::save`, since they build the library without
`cfg(test)`.

## Reading, and what happens when it goes wrong

`settings::load` never fails:

- **Missing file:** the defaults.
- **Unreadable file** (not valid JSON, or wrong types): the defaults, and the
  file is copied to `settings.json.unreadable` first, so nothing is lost when the
  next save overwrites it.
- **Written by a newer Undavi** (`version` above `CONFIG_VERSION`): read as far as
  possible, and copied to `settings.json.v<N>` first, since saving drops fields
  this version doesn't know.
- **Out-of-range values** (a hand-edited file): pulled back into range by the
  `clamped` methods, or, for a shader's settings, when the shader reads them.
- **A shader that's gone or doesn't compile:** Bars (or Album art) stands in,
  and the pick and its values are kept for when the file is back.
- **A preset file that can't be read:** it's skipped (and said so on stderr), and
  left as it is.

## Versions and migrations

`version` is the file format, `settings::CONFIG_VERSION` the current one.

| Version | Undavi | Change |
|---|---|---|
| 0 | Muvijo, early Undavi | Files without a `version` field. Visuals presets also stored tuning. |
| 1 | 0.9 | Adds `version`. Old Visuals presets' tuning moves to Tuning presets. |
| 2 | 0.10 (never released on its own) | Visualizers and backgrounds become shaders with their own settings. The old Visuals fields (bar count, mirror, corners, glow, …) move into `values` for Bars, Radial and Wave (and a custom visualizer that was picked), the old background fields (layout, motion, blur, pulse, …) into `background_values` for Album art and Ambient, and the solid color into Solid's; `style` and `bg_mode` pick the shader. In the settings and in every preset. |
| 3 | 0.10 (never released on its own) | The Appearance panel splits into Background and Interface: `appearance` becomes `background` (`shader` and `values`) and `interface` (everything else), and each Appearance preset becomes a Background preset and an Interface preset of the same name (identical Interface presets are kept once). |
| 4 | 0.10 | One `sections` object, where each section of the settings window has its `settings`, `presets` and the preset in use (`selected`). Visuals splits into Visualizer and Colors (which also gets the accent); Interface into Now playing, Lyrics and General, with its effects joining Background. Presets split the same way and keep their names; parts that are only the defaults are left out, identical ones are kept once, and what a preset didn't store before is filled in from the current settings (an Appearance preset's background keeps its own effects). |
| 5 | 1.0 (from 1.0.0-beta) | Presets and groups become files in the presets folder, and are named rather than numbered: the preset in use and those in groups point to one by name. The presets in an older file are kept whole until the first save writes them to the folder (as presets of every setting). |

Most changes don't need a new version:

- **New field:** give it a default (every settings struct is `#[serde(default)]`).
- **Renamed field or value:** keep the old name as an alias, e.g.
  `#[serde(alias = "smoothing")] spread` or
  `#[serde(rename = "undavi", alias = "blue")] Undavi`.
- **Changed type:** a custom `deserialize_with` that accepts both, like
  `split_or_bool` for the old `stereo` switch.

Bump the version only when old data has to be *transformed*:

1. Increase `CONFIG_VERSION` and add a row to the table above and to its doc
   comment.
2. Add a step to `src/settings/versions.rs` that transforms the JSON of the version
   before, like `upgrade_to_v4`, and call it from `settings::upgrade`, which
   `settings::load` runs before reading the file into the structs.
3. Add a test in `tests/settings.rs` that loads a file of the old version.

A built-in shader's settings are part of the format too: renaming a setting id
or an option label loses what people saved under the old one, unless the
migration renames it.
