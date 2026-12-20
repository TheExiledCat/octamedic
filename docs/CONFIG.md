# Configuration

OctaMEDIC keeps the settings that aren't part of a song in `config.toml`. It's written with the
defaults the first time the app starts, and saved again whenever you change a setting in the app,
so you rarely need to edit it by hand. Close the app before you do, or it may write over your
changes. Whenever the app or the configurer saves, it rewrites the file, so comments in it are not
kept, and the app only keeps the settings it knows about.

## The easiest way to change settings

The zip has a second program, `octamedic-configurer` (`octamedic-configurer.exe` on Windows). Open
it and it lists every setting in `config.toml` by the name it has in the file (`graphics`,
`output.preview_gain`, `midi.offset_ms`), grouped by section, followed by the screen filters.
Move with the arrow keys or the mouse, press Enter to change something and `S` to save. Each setting
has a line of explanation under the list. A key it doesn't know, like one a newer OctaMEDIC added,
is listed too and can be changed as a plain on/off, number or text.
You can also open the settings folder from it, and start OctaMEDIC when you're done.

Some things to know:

- Close OctaMEDIC first. It writes `config.toml` when it closes, which would overwrite what you
  saved.
- Changes apply the next time OctaMEDIC starts.
- It looks for OctaMEDIC in its own folder, so keep the two together. If it doesn't find it, the
  start button is greyed out, and everything else still works.
- If `config.toml` is broken, it says so and offers to start from the defaults. The old file is
  kept as `config.toml.bak`.
- Saving only changes the settings you changed: every other setting in the file stays as it was.
  The file is written out again, though, so comments in it are not kept.
- It doesn't change the keyboard shortcuts yet, and it can't reorder the screen filters or change
  their values, only turn them on and off. Edit the file for those.

## Where it is

| System | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\octamedic` |
| Linux | `~/.config/octamedic` |
| macOS | `~/Library/Application Support/octamedic` |

`shortcuts.toml`, with the shortcuts you add to the FILES screen, is in the same folder, and so is
`crash.log`. `crash.log` holds the last crash, if there was one, and is worth attaching to a bug
report. When the app crashes, a message says so and has a button that opens it.

`profile.txt` is there too: how smoothly OctaMEDIC ran, written each time it closes normally (see
[`profiler`](#profiler)). It describes the last session only, and is worth attaching to a report
about OctaMEDIC feeling slow.

## An example

```toml
video = "pal"
graphics = "auto"
profiler = true
check_updates = true
fullscreen = false

[input]
device = "alsa:pulse"
channel = "left"
gain = 0.0
hear = true

[output]
device = "alsa:pulse"
mono = false

[midi]
offset_ms = -30

[midi.input]
id = "24:0"
name = "USB MIDI Keyboard:USB MIDI Keyboard MIDI 1"

[midi.output]
id = "20:0"
name = "Synth:Synth MIDI 1"

[[filters]]
kind = "curvature"
enabled = true
amount = 0.04

[[filters]]
kind = "vignette"
enabled = false
strength = 0.6
size = 0.3
roundness = 0.4
```

Anything left out takes its default. If the file can't be read, or has a value that makes no sense
(like `video = "secam"`), it's renamed to `config.toml.bak` so nothing is lost, the app starts with
the defaults, and a notification says what was wrong.

## shortcuts.toml

The list on the right of the FILES screen holds the places the file browser can jump to. The ones
OctaMEDIC finds itself (Projects, Home, Desktop, Documents, Downloads, Music, Pictures, and the
drives) aren't in this file. `shortcuts.toml` has the ones you add, with the ADD SHORTCUT button
under that list. It's created empty the first time the app starts and saved as you change a
shortcut, so you rarely need to edit it by hand. Close the app before you do.

```toml
[[shortcut]]
name = "Samples"
path = "/home/me/samples"
priority = 3

[[shortcut]]
name = "Songs"
path = "/home/me/songs"
priority = 0
```

| Key | Default | What it does |
|---|---|---|
| `name` | | What the list shows, followed by a colon. |
| `path` | | The folder it opens. A folder that's missing stays in the list, like a drive that's unplugged, and clicking it says "Can't open folder". |
| `priority` | `0` | Its place in the whole list, counting the shortcuts OctaMEDIC adds itself: `0` puts it first, above Projects, and `3` puts it after the fourth entry. A number past the end puts it last, and shortcuts with the same number keep the order they have in the file. The app saves each one's place as you reorder them. |

The drives are part of that count, and they differ from one machine to the next, so a shortcut
can end up beside different neighbours when drives come and go.

ADD SHORTCUT opens a dialog to move, add, remove and edit (the Edit button: name and path) your
shortcuts. The ones OctaMEDIC adds itself are grayed out there. A new shortcut is dropped if its
name or path is empty when you close its Edit dialog.

If the file can't be read, or isn't valid TOML, it's renamed to `shortcuts.toml.bak` so nothing is
lost, the list starts without your shortcuts, and a notification says what was wrong, the same as
for `config.toml`.

## Settings

### `video`

`"pal"` (the default) or `"ntsc"`: the Amiga's video standard. It sets the screen's height and the
clock the player runs on, so songs play at the speed they would on that machine. Ctrl+F12 switches
between them in the app.

### `graphics`

What the screen is drawn with. `"auto"` (the default) tries Vulkan, Metal or DirectX 12 first,
then OpenGL. If the window stays white or closes as soon as it opens, try another:

| Value | Works on |
|---|---|
| `"dx12"` | Windows |
| `"vulkan"` | Windows and Linux, with a Vulkan driver |
| `"gl"` | Windows and Linux |
| `"metal"` | macOS |
| `"software"` | Anything. Draws without the graphics card, so it's slower, and screen filters run on the processor |

The `OCTAMEDIC_GRAPHICS` environment variable takes the same values and wins over the file, to try
one without editing it. On Windows, from a Command Prompt in the folder you unzipped:

```bat
set OCTAMEDIC_GRAPHICS=dx12
octamedic_gui.exe
```

The crash log says which backend was asked for and which graphics card and driver were picked.

### `check_updates`

`true` (the default) or `false`. When OctaMEDIC starts it asks GitHub in the background whether a
newer release exists, and shows "OctaMEDIC x.y.z is out" in a dialog with the release link and Patch notes and Download buttons if
so. Nothing is sent but the request, and being offline just skips it. With `false` it never
connects. `mmd_cli` does the same and prints the line to stderr; `--no-update-check` skips it.

### `profiler`

`true` (the default) or `false`. Records how smoothly OctaMEDIC runs (frame rate, how long each
frame takes, late frames) and saves it to `profile.txt` in the same folder when you quit. It uses
almost no processor time. With `false` nothing is measured and `profile.txt` isn't written, and one
left from an earlier session stays as it was. It takes effect the next time OctaMEDIC starts.

Ctrl+Shift+F10 shows the live numbers in a box on the screen, and says so in the notification bar
if this is `false`.

### `fullscreen`

`false` (the default) or `true`: whether OctaMEDIC starts filling the screen. Alt+Enter (the left
Alt key; on a Mac Ctrl+Cmd+F works too) switches between fullscreen and a window while it runs, and
the choice is saved, so it's how it starts next time.

Fullscreen switches the monitor to the lowest resolution it has that holds the whole screen
(640x512 or more) and lets the monitor scale the picture, which is less for the computer to draw.
Where that isn't possible it uses a borderless window over the desktop instead: on Wayland, which
can't change the resolution, and when the monitor has no mode that big or refuses it. The crash log
says which one was used. If the monitor is left at the wrong resolution after a crash, see
[SUPPORT.md](SUPPORT.md#my-monitor-stays-at-a-low-resolution-after-fullscreen).

### `[input]`

Set in the app with VOL's INPUT button.

| Key | Default | What it does |
|---|---|---|
| `device` | left out | The sound device the sample editor records from, by its system id. Leave it out for the system's default input. |
| `channel` | `"mixed"` | Which of its channels: `"left"`, `"right"`, or `"mixed"` for their average. A mic on one input of an audio interface's pair, like input 1 of "Analogue 1 + 2", needs `"left"` (or `"right"` for input 2): mixed, it comes through at half level. |
| `gain` | `0.0` | In decibels, from -20 to 30: raises a quiet input, or lowers a hot one. MONITOR, RECORD and what you hear all get it, clipped at full scale, so the monitor shows what will clip. |
| `hear` | `true` | Plays the input through the output while MONITOR or RECORD listens, like OctaMED. Turn it off if it feeds back: a mic near the speakers, or an input that's a loopback of the output. |

### `[output]`

Set in the app with VOL's OUTPUT button.

| Key | Default | What it does |
|---|---|---|
| `device` | left out | The sound device to play through, by its system id. Leave it out for the system's default device. |
| `mono` | `false` | Mixes the four channels to mono instead of the Amiga's hard left and right. |
| `preview_gain` | `0.0` | How loud previews play (right-clicking a file in the browser, and the Preview button of the load dialog), in decibels down from the full volume, from -40 to 0. |

### `[midi]`

Set in the app with the MIDI page's CONFIG button. The section is left out until you pick a port or an offset.

| Key | Default | What it does |
|---|---|---|
| `offset_ms` | left out | Milliseconds the MIDI goes out after the sound, from -200 to 200. Negative sends it earlier, by holding the sound back, which is for a synth that sounds later than the samples. Left out for 0. |
| `input` | left out | The MIDI port a keyboard plays from, as a table with the port's `id` and `name`. Leave it out for none. A port that isn't there when it's listened to says so, and stays saved for when it's plugged in again. |
| `output` | left out | The MIDI port to send to, in the same form. Leave it out for none. |

A port is saved with both its `id` and its `name`. The system's id for a port can change between
runs (on Linux it's the number ALSA gives the device as it connects), so when the id no longer
belongs to a port with that name, the port with the name is used. The name is saved without the
number ALSA ends it with. Two identical devices are told apart by their ids.

### `[[filters]]`

The screen filters, set in the app with Ctrl+F11, in the order they run. Each `[[filters]]` entry
is one filter:

| Key | Default | What it does |
|---|---|---|
| `kind` | | Which filter, from the table below. Entries with a kind OctaMEDIC doesn't know are skipped. |
| `enabled` | `true` | Whether it's switched on. |
| settings | see below | The filter's settings, by the names in its Edit dialog in lowercase. Missing ones take their default, out of range ones are clamped. |

| `kind` | Settings (range, default) |
|---|---|
| `scanlines` | `strength` (0 to 1, 0.3), `spacing` (1 to 8 lines, 2) |
| `chroma` | `offset` (0 to 8 pixels, 1) |
| `vhs_wobble` | `amount` (0 to 8 pixels, 1.5), `wavelength` (4 to 256 lines, 64), `speed` (0 to 4, 0.5), `jitter` (0 to 4, 0.5) |
| `color` | `hue` (-180 to 180 degrees, 0), `saturation` (0 to 2, 1), `brightness` (0 to 2, 1), `contrast` (0 to 2, 1), `warmth` (-1 to 1, 0) |
| `curvature` | `amount` (0 to 0.25, 0.04) |
| `vignette` | `strength` (0 to 1, 0.6), `size` (0 to 0.9, 0.3), `roundness` (0 to 1, 0.4) |
| `noise` | `amount` (0 to 0.5, 0.08) |

Filters before `curvature` in the list work on the screen's own pixels, and filters after it work
on the finer pixels curvature is given, so for example scanlines placed before it bend with the
tube.
