# Changelog

## v0.2.3 - 2027-01-01

A small patch: long samples play as they would on an Amiga, and two fixes for editing.

### Changed

- **Samples longer than 128 KB**, such as long WAVs, are cut off during playback as they would be
  on an Amiga, where the length wraps around: a 160 KB sample plays its first 32 KB, and a 192 KB
  one its first 64 KB. The rest is silent, but the play position still moves through it. While the
  selected sample is past that point, the sample editor says "Sample too large (128kb max)"

### Fixed

- Moving to another track with **Alt+Left** or **Alt+Right** now always lands on the note column,
  as in OctaMED, instead of keeping the column you were in. This also applies when the cursor is
  set to move to the next track after typing
- **PASTE** in the sample editor no longer does anything on an empty sample, which used to leave the
  waveform zoomed in on nothing. CBUFF>S still puts the clipboard into an empty slot

### Known issues

- A looped sample longer than 128 KB only starts looping after its full length, where an Amiga
  would loop as soon as the part it can play ran out

## v0.2.2 - 2026-12-31

Hot save, typing in the instrument's loop, holding down step buttons, and an easier time with the
loop markers in the sample editor.

### Added

- **Ctrl+S** saves the song over the file it was last loaded from or saved to, in the same format,
  without asking. Until a song has been loaded or saved with SAVE SONG, it says so instead. Clearing
  the song or loading another one forgets the old file
- **R/B and R/L** in the instrument panel can be typed in. The number is taken when you press
  Enter or click elsewhere, and Escape leaves the loop as it was:
  - R/B moves the loop and keeps its length. On a sample without a loop, it starts one that runs
    to the end of the sample
  - R/L sets the loop's length, and `0` turns the loop off
  - The start goes on an even byte and the loop stops at the end of the sample. A loop too short
    to keep, or one starting past the end, is turned down and the old numbers come back
- Holding down a button keeps it stepping:
  - The sample editor's loop arrows, which move the selected end of the loop faster than other
    buttons repeat, as each step is only 2 samples
  - The sample editor's buttons that move the loop to the next zero crossing
  - The four LINES arrows in the block panel

### Changed

- The **TIMER** restarts when you play the song or the block from the start. Continuing the song
  or block leaves it running
- **Escape** in the LINES, DIR and FILE boxes now gives up on what was typed. Before, it was taken
  like Enter
- A click in the black bars around the screen lands on the nearest edge of the screen. Before, it
  was ignored, even where the pointer was drawn right on the edge

### Fixed

- A loop marker on the very edge of the sample editor's waveform, like a loop starting at sample 0,
  can be grabbed now. Its flag was off the screen, which left only the thin line to grab
- Clicking away from the DIR box without changing it no longer reloads the folder, which lost the
  selected file

### Removed

- The delete file button above the file browser. **DEL FILE** in the header does the same thing.
  The delete folder and new folder buttons are still there

## v0.2.1 - 2026-12-29

A hotfix for the block and play sequence buttons, plus range shortcuts.

### Added

- **Ctrl+C, Ctrl+X and Ctrl+V** in the block editor copy, cut and paste the range, like the range
  buttons
- The notification bar says what was done on every copy, cut and paste of a range, track or
  block, for example "Copy Track" or "Paste Block"
- An **empty slot** after the last entry of the play sequence list, as in OctaMED. Next from the
  last entry moves onto it. There, + writes block 00, - deletes the previous entry, INS writes
  00, INS with the arrow writes the current block, and DEL does nothing. It stays selected while
  the song plays

### Changed

- Copying or cutting a range with none selected now says "Please select range first."

### Fixed

- **NEW BLOCK** and **DEF** only create the block now. They no longer add it to the play sequence
  or switch to it. **NEW HERE** still inserts the block before the current one, renumbers the
  sequence and selects it

## v0.2.0 - 2026-12-20

Pitch and volume effects, STS, a notice when a new version is out, and fixes for MIDI keyboards,
MIDI sync, SPC and saved colours.

### Added

- **Effects** in the block editor, for sample tracks and for MIDI instruments. They run on every
  tick of a line, the first one included:
  - **01** and **02** slide the pitch up and down, `xx` is the amount for each tick. On a MIDI
    instrument they move the pitch bender
  - **03** slides to the note on the line without playing it, `xx` is the speed, and `00` keeps the
    last speed. On a MIDI instrument it sets the pitch bender to a value, `80` lowest, `00` centre
    and `7F` highest
  - **09** sets the secondary tempo, the ticks per line, from `01` to `20`. It lasts until the
    song is played again
  - **0D** slides the volume, `x` up or `y` down. On a MIDI instrument it sends channel pressure
  - **0F** with `FF8` and `FF9` turns the low-pass filter off and on, `FFD` sets the pitch to the
    note without playing it, `FFE` stops the song and `FFF` stops the note on that track, MIDI
    notes included
  - **19** starts the sample `xx` times 256 bytes in, like ProTracker's 9xx
- **STS** on the play panel works. With it on, the effects that go on every tick, the slides and
  the volume slide, skip the first tick of a line, for SoundTracker modules
- A **notice when a new version is out**. When OctaMEDIC starts it asks GitHub for the latest
  release in the background, and if it is newer than the one you have, a dialog shows the version
  with a link that opens the release page. `octamedic-configurer` and `config.toml` have the new
  `check_updates` setting to switch it off, and `mmd_cli` prints a line and takes
  `--no-update-check`. It needs `curl`, which Windows 10 and later, macOS and most Linux systems
  have. Without it, or without a connection, nothing is shown

### Changed

- With **SP** on, the up and down arrows move to the next or previous multiple of the SPC value
  instead of jumping by it, and entering a note still moves down by the SPC value. An SPC of 0
  works like 1
- A MIDI keyboard's notes now play as they come in instead of at the next frame, and playing
  legato, pressing a key before letting go of the last one, no longer cuts the notes off
- MIDI **start**, **continue** and **stop** are only sent with **SEND SYNC** on, as in OctaMED. A
  song that starts from the top sends start. From anywhere else it sends the position in the song
  first and then continue, so a synced device carries on from the same place

### Fixed

- Colours changed on the colour panel are saved in the module. Before, they were lost when you
  saved, and changing them didn't count as an unsaved change

### Known issues

- **03** and **FFD** work out their note without the octave copies of a multi-octave sample
- In a song, changing to a block that isn't in the sequence plays that block on its own, looping,
  from the row it was on. The song doesn't carry on, and the notes that were sounding are cut off
- Fullscreen hasn't been tried on macOS
- **EXT SYNC** is only a switch, nothing follows a MIDI clock that comes in. The MIDI **preset**
  slider and box don't do anything yet and no program changes are sent
- With SEND SYNC on, the clock keeps going after stop, and its pulses are sent together at the
  start of each tick rather than evenly spaced
- In a folder with over 200 entries, adding a folder or deleting a file while another file further
  down is selected can clear the selection
- Ctrl+F1 to F4 are workspace shortcuts on some Linux desktops, so the desktop may take them

## v0.1.2 - 2026-12-12

A way to run OctaMEDIC on old computers, a program for changing the settings when the app won't
open, a timing report for slowness, fullscreen, and changing blocks and rows while a song plays.

### Added

- A **software renderer** for machines where the window stays white or closes, like older Intel
  graphics or an old ThinkPad. It draws without the graphics card. Turn it on with
  `graphics = "software"` in `config.toml`, with `octamedic-configurer`, or try it once with the
  `OCTAMEDIC_GRAPHICS=software` environment variable (docs/SUPPORT.md has the commands for each
  system). The window title then ends in "software". It's slower than the normal way, and the
  screen filters are worked out by the processor, so turn them off if it gets choppy
- **`octamedic-configurer`**, a settings program that opens in a terminal window. It's in every GUI
  zip, next to the app (on a Mac, next to `OctaMEDIC.app`), and works even when the app won't open.
  It lists every setting in `config.toml` with a line of explanation, you change them with the
  keys or the mouse and press `S` to save. **Start OctaMEDIC** launches the app from it and
  **Open settings folder** opens the folder. Close OctaMEDIC before you save, and changes apply
  the next time it starts. It can't change the keyboard shortcuts yet, and the screen filters can
  only be turned on and off. docs/CONFIG.md has the details
- **`profile.txt`** in the settings folder: how smoothly OctaMEDIC ran, written each time you quit
  normally. Attach it to a report about OctaMEDIC feeling slow. The new `profiler` setting turns
  it on and off and is on by default
- **Ctrl+Shift+F10** shows a live box of frame timing numbers: frame rate against the target, the
  slowest frames, how long a frame takes and how many were skipped or late. It needs `profiler`
  to be on
- **Fullscreen** with the left **Alt+Enter** (also **Ctrl+Cmd+F** on a Mac). It switches the
  monitor to the lowest resolution that holds the screen and lets the monitor scale the picture,
  which is less for the computer to draw. Where the monitor can't do that, like on Wayland, it
  uses a borderless window over the desktop instead. The new `fullscreen` setting is saved when
  you toggle it, so it's how OctaMEDIC starts next time. If the monitor is left at a low
  resolution after a crash, docs/SUPPORT.md says how to put it back
- docs/SUPPORT.md has new help for older graphics cards (try the software renderer), for
  OctaMEDIC feeling slow, and for a monitor stuck at a low resolution after fullscreen

### Changed

- Changing the block while a song or block is playing no longer restarts it. The block arrows
  on the status bar, the first and last block buttons and their keys now switch to the block under
  the playhead: it keeps the row and tick it was on, and the notes that are sounding keep
  sounding. In a song the sequence position moves to where that block is
- Moving the cursor up or down in the block editor while playing jumps playback to that line
  straight away, without waiting for the block to end and without cutting off notes. While
  stopped, it still plays the line only if play on move is on
- Choosing a sequence position while a song plays now plays the block after that position once
  the current block ends, as in OctaMED, instead of that position's own block. The chosen
  position stays selected until the song gets there
- The window title shows the target rate (`OctaMEDIC (PAL 50 Hz)`), not the measured frame rate,
  so it no longer changes while you play
- `config.toml` gets the new keys `profiler` and `fullscreen`, and `graphics` takes `software`.
  Older files load as they are. When the app or the configurer saves, the file is written out
  again, so comments in it are not kept

### Known issues

- In a song, changing to a block that isn't in the sequence plays that block on its own, looping,
  from the row it was on. The song doesn't carry on, and the notes that were sounding are cut off
- On some Windows machines, often with older graphics cards, the window stays white and closes.
  The software renderer is the way around it for now, and the cause isn't known yet. Please add
  your `crash.log` and graphics card to
  [issue #53](https://github.com/TheExiledCat/octamedic/issues/53)
- The software renderer hasn't been tried on the old hardware it's for yet
- Fullscreen hasn't been tried on macOS
- **EXT SYNC** is only a switch, nothing follows a MIDI clock that comes in. The MIDI **preset**
  slider and box don't do anything yet and no program changes are sent
- With SEND SYNC on, the clock keeps going after stop, and its pulses are sent together at the
  start of each tick rather than evenly spaced
- In a folder with over 200 entries, adding a folder or deleting a file while another file further
  down is selected can clear the selection
- Ctrl+F1 to F4 are workspace shortcuts on some Linux desktops, so the desktop may take them

## v0.1.0 - 2026-12-09

MIDI in and out, previews in the file browser, and folders you can make and delete there.

### Added

- The **MIDI page** works. **MIDI ACTIVE** switches MIDI on, **INPUT** listens to a MIDI keyboard
  and **SEND SYNC** sends the clock. **NO MIDI** and the channels **1 to 16** pick where each
  instrument's notes go. The channel is saved with the song, in OctaMED's own field, and an
  instrument with a MIDI channel and no sample is kept even if it has no name
- **CONFIG** on the MIDI page picks the input and output ports and a timing **offset**, and
  changes apply as you make them. Ports are saved by name as well as number, so a keyboard that
  comes back under a different number is still found. An unplugged port says so and stays
  saved for when it's back. The sections are described in `docs/CONFIG.md`
- Notes from a MIDI keyboard play the active instrument and are entered into the block editor
  like the computer keyboard's
- Notes out: an instrument with a channel sends its notes there, with the **0C** command as the
  note's velocity (0 to 64 becomes 1 to 127) when it's on the same line as the note. A note ends
  with its hold or the next note. Instruments with a channel and a
  sample do both
- Playing sends MIDI **start**, **continue** and **stop**, and stopping sends all notes off on
  every channel. With SEND SYNC on it also sends the **clock**, 24 pulses a beat at any tempo
  setting
- The **offset** moves the MIDI earlier or later than the sound: a positive one holds the MIDI
  back, a negative one holds the sound back, up to 200 ms either way. It only holds the sound back
  while a MIDI output is open
- The debug console (**Ctrl+`**) shows the MIDI going in and out, apart from the clock
- **Previews** in the file browser: right-click a file to hear it before loading it, on a channel
  of its own so the song keeps playing. **Preview gain** in `config.toml` sets how loud they are
  (from -40 dB to 0)
- The file browser's **New folder** button makes a folder in the one you're in, and the two trash
  can buttons delete the selected file or the folder you're in, each after asking. The selected file
  is drawn inverted, sizes show in KiB, MiB and so on, and the selected file's name slides when it's
  too long to fit
- Big folders open at once: the first 200 entries show immediately and the rest fill in while you
  look
- **Ctrl+F1 to F10** show the panels, in OctaMED's order: FILES, PLAY, INSTR, BLOCK, EDIT, MISC, VOL,
  MIDI, TRANS and RANGE. **Ctrl+A** switches the cursor advance on and off, like the SP gadget
- `ROADMAP.md` lists what's done and what's still to come

### Fixed

- On Windows, Alt+Space no longer opens the window's system menu, so it continues the block as in
  OctaMED. F10 and tapping Alt don't open it either. Alt+F4 still closes the window

### Known issues

- **EXT SYNC** is only a switch, nothing follows a MIDI clock that comes in. The MIDI **preset**
  slider and box don't do anything yet and no program changes are sent
- With SEND SYNC on, the clock keeps going after stop, and its pulses are sent together at the
  start of each tick rather than evenly spaced
- In a folder with over 200 entries, adding a folder or deleting a file while another file further
  down is selected can clear the selection
- Ctrl+F1 to F4 are workspace shortcuts on some Linux desktops, so the desktop may take them

## v0.0.4 - 2026-11-30

OctaMED's 5-8 channel player, and a block editor that shows 8, 12 and 16 tracks the way OctaMED
does.

### Added

- The **CH.MODE 4 5 6 7 8** buttons on the PLAY page work. 5 to 8 switches to OctaMED's split
  channel player, which plays two tracks on one audio channel by mixing them in software: track 0
  shares a channel with track 4, 1 with 5, and so on. 5 splits one of the four channels, 8 splits
  all of them. The two tracks are added together and clipped at 8 bits, so loud samples distort,
  which is why OctaMED has you halve them. The stereo stays left, right, right, left. The mode is
  saved with the song, with the 5-8 channel flag and the channel split OctaMED uses, so songs made
  in OctaMED's 5-8 channel modes load into the right one
- Switching from 4 channels to 5-8 asks **Halve the volume of all samples? (Y/N)**, and Y halves
  every sample in the song. While the split player is on, instruments you load are halved too.
  Hold **Shift** when you click to load one at its full volume
- In the split player the tempo works like OctaMED's: it plays in SPD mode with a primary tempo of
  at most 10, and loop starts and lengths round down to steps of 400 bytes, counted from the start
  of the sample. The song keeps its own tempo and loops, only what you hear changes. The same
  goes for `mmd_cli play` and `mmd_cli render`
- The **TRKS 4 8 12 16** buttons on the BLOCK page set how many tracks the block has, and
  **DEF** and **NEW HERE DEF** make blocks of 8 tracks while the split player is on
- Blocks of 8, 12 and 16 tracks show every track at once, in the fonts OctaMED uses for them. The
  track numbers over the tracks are hex, 0 to F, and the VU meters and oscilloscopes of the first
  four tracks show at every size

### Changed

- The block editor no longer scrolls sideways. Ctrl+Left and Ctrl+Right, which jumped a screen of
  tracks, are gone
- Songs with more than four tracks that aren't in a 5-8 channel mode now only play their first
  four, like OctaMED, in the GUI and in `mmd_cli play` and `mmd_cli render`. Pick CH.MODE 5 to 8
  to hear the rest
- The 1 and 4 in the status row and the tempo numbers look like OctaMED's, and so do the track
  numbers over the block

### Known issues

- The **HQ** button next to CH.MODE is switched off, and there is no HQ mode yet
- The split player doesn't have OctaMED's other limits: synth and hybrid sounds, MIDI, default
  instrument volumes and the volume panel's relative volumes work as in the 4 channel player
- In split mode a loop shorter than 400 bytes doesn't loop, which hasn't been checked against
  OctaMED
- In the 8 track block view the VU meters may sit a few pixels away from OctaMED's, and in the 12
  and 16 track view the letters other than C and H are redrawn to match instead of copied

## v0.0.3 - 2026-11-15

Sampling from a microphone or line input in the sample editor, shortcuts you can add to the file
browser, and copy and paste in text fields.

### Added

- Sampling in the sample editor, with a real input. **MONITOR** shows what comes in, a column per
  sample, until you press a mouse button. **RECORD** fills the sample buffer at PITCH's rate: the
  notification bar says how long that takes, the left mouse button starts it and the right one
  stops it (or gives up before it starts). BUFFSIZE sets how much is recorded
- VOL's **INPUT** button opens a dialog for the input: the device, which channel (left, right or
  both mixed), gain in decibels for a quiet input, and whether you hear it through the output while
  sampling. It's saved in `config.toml`, and
  [CONFIG.md](https://github.com/TheExiledCat/octamedic/blob/main/docs/CONFIG.md#input) has every
  setting
- Your own shortcuts on the FILES screen. **ADD SHORTCUT**, under the shortcut list, opens a dialog
  where you add folders, change their name and path with Edit, remove them and move them up and
  down. They can go anywhere in the list: before Projects, between the other places, or after the
  drives. The places OctaMEDIC finds itself are shown grayed out. A shortcut with no name or no path
  is dropped when you close its Edit dialog. They're kept in `shortcuts.toml` next to `config.toml`,
  and [CONFIG.md](https://github.com/TheExiledCat/octamedic/blob/main/docs/CONFIG.md#shortcutstoml)
  says how it works
- Copy, cut and paste in text fields: Ctrl+C, Ctrl+X and Ctrl+V, through the system clipboard, so
  you can paste in from other programs. Pasted line breaks are left out

### Changed

- Shortcut names on the FILES screen are followed by a colon, like the Amiga's volume names
- If `shortcuts.toml` can't be read, it's renamed to `shortcuts.toml.bak` and a notification says
  what was wrong, the same as for `config.toml`

### Fixed

- Closing a debug build on Windows no longer panics with "attempt to subtract with overflow"

### Known issues

- The input needs a sound device that can record. Without one, MONITOR and RECORD say **NO INPUT**
  with the reason
- Copy and paste uses the system clipboard where there is one. Without one, like a Linux session
  with no display, it only copies between text fields inside OctaMEDIC
- A shortcut's place in the list counts the drives too, and those differ from one machine to the
  next, so a shortcut can end up beside different neighbours when drives come and go
- A shortcut with a folder name that isn't valid text can't be saved
- On some Windows machines, often with older graphics cards, the window stays white and closes.
  The cause isn't known yet: try another backend as in v0.0.2's notes, and please add your
  `crash.log` and graphics card to
  [issue #53](https://github.com/TheExiledCat/octamedic/issues/53)
- A crash that ends the program without an error, like a stack overflow or a crash inside the
  graphics driver, still leaves no crash log.
  [SUPPORT.md](https://github.com/TheExiledCat/octamedic/blob/main/docs/SUPPORT.md#it-closes-with-no-message-and-no-crash-log)
  says how to find out what happened
- Low volume commands go silent when the track or master volume is below 64: `0C01` on a track at
  63 rounds down to nothing. What the real OctaMED does here still needs checking
- Sample editor: REV over a range that crosses from one octave of a multi-octave sample into
  another scrambles the sample, even though its length stays the same
- macOS: double-clicking a module in Finder doesn't open it. Pass it with
  `open -a OctaMEDIC --args /path/to/song.mmd1` instead, with OctaMEDIC closed
- The builds aren't signed or notarized, so Windows and macOS warn the first time they open.
  [SUPPORT.md](https://github.com/TheExiledCat/octamedic/blob/main/docs/SUPPORT.md) says how to get
  past it

## v0.0.2 - 2026-11-11

A hotfix, mostly for the people whose window stays white and closes on Windows: a setting to try
another graphics backend, and crash reports that say what went wrong. Plus two fixes.

### Added

- A message when OctaMEDIC crashes, with a button that opens the crash log: **Yes** on Windows,
  **Open crash log** on macOS and Linux. On Linux it needs `zenity` or `kdialog`; without either,
  the crash is only written to the log
- A setting for the graphics backend, for when the window stays white or closes straight away:
  `graphics` in `config.toml`, or the `OCTAMEDIC_GRAPHICS` environment variable to try one without
  editing the file. It takes `auto` (the default), `dx12`, `vulkan`, `gl` or `metal`. On Windows,
  from a Command Prompt in the folder you unzipped:

  ```bat
  cmd /c "set OCTAMEDIC_GRAPHICS=dx12&& octamedic_gui.exe"
  ```

  [CONFIG.md](https://github.com/TheExiledCat/octamedic/blob/main/docs/CONFIG.md#graphics) has
  which works where
- [SUPPORT.md](https://github.com/TheExiledCat/octamedic/blob/main/docs/SUPPORT.md): fixes for
  what people run into on each system, from the Windows and macOS warnings about unsigned apps to
  a window that won't open, missing libraries on Linux and no sound

### Changed

- `crash.log` now has every error from the run that crashed, not just the last one. It starts with
  your system, the graphics backend asked for, the graphics card and driver that were picked, the
  startup errors and any warnings, so it's worth attaching to any report about the window

### Fixed

- When a frame couldn't be drawn, the GUI closed without a message and without writing a crash
  log. Both happen now
- Notes above octave 6 on multi-octave instruments (IFF 3 and 5 octave samples), from a high
  octave or a big transpose, stopped all sound. They play in octave 6 now, the way plain samples
  play notes above B-3 in B-3's octave. This also fixes playing and recording such songs with
  `mmd_cli`
- A button that opened a prompt or dialog when pressed, like LOAD SONG with unsaved changes, stayed
  pressed afterwards and took the next mouse release wherever it was: a scroll bar kept following
  the pointer with no button held, and a repeating arrow kept stepping whenever it was hovered

### Known issues

- On some Windows machines, often with older graphics cards, the window stays white and closes.
  The cause isn't known yet: try another backend as above, and please add your `crash.log` and
  graphics card to [issue #53](https://github.com/TheExiledCat/octamedic/issues/53)
- A crash that ends the program without an error, like a stack overflow or a crash inside the
  graphics driver, still leaves no crash log.
  [SUPPORT.md](https://github.com/TheExiledCat/octamedic/blob/main/docs/SUPPORT.md#it-closes-with-no-message-and-no-crash-log)
  says how to find out what happened
- Low volume commands go silent when the track or master volume is below 64: `0C01` on a track at
  63 rounds down to nothing. What the real OctaMED does here still needs checking
- Sample editor: REV over a range that crosses from one octave of a multi-octave sample into
  another scrambles the sample, even though its length stays the same
- macOS: double-clicking a module in Finder doesn't open it. Pass it with
  `open -a OctaMEDIC --args /path/to/song.mmd1` instead, with OctaMEDIC closed
- The builds aren't signed or notarized, so Windows and macOS warn the first time they open.
  [SUPPORT.md](https://github.com/TheExiledCat/octamedic/blob/main/docs/SUPPORT.md) says how to get
  past it

## v0.0.1 - 2026-11-08

The first demo. Someone who knows OctaMED Pro v4 can sit down, make a short song from samples start
to finish, save it, and open it again later, here or in the real OctaMED. The original OctaMED
manual is the manual; what's different is listed below. Anything that isn't there yet is ghosted
in the interface and says "Not implemented yet".

### Added

**The editor (GUI)**

- OctaMED Pro v4's screen, redrawn pixel for pixel: its panels, gadgets, fonts, 12-bit palette and
  keys
- Paula's four channels emulated with the PAL or NTSC clock, OctaMED v4's period tables with
  finetune, and the LED filter on the FILTER button
- Songs: loading MMD0 and MMD1 modules with their notes, instruments and song settings, saving as
  MMD1 with instruments (SAVE SONG), which the real OctaMED opens, CLEAR SONG and CLEAR ALL
- Play and continue song or block, with tempo and the volume command (0C), read as hex or decimal
  per VOL's HEX/DEC. Shift-click on HEX/DEC converts the song's volume commands so they play the
  same
- Instrument and sample editor previews play on a channel of their own, so they don't cut into the
  song's tracks
- The block editor: notes, instruments, command digits, holds (-|-), highlights and octaves,
  deleting and inserting notes, spaces and tracks (Del, Backspace and their Shift and Alt
  versions), and selecting ranges with a right drag, SELECT TRACK, SELECT BLOCK and CANCEL
- Cut, copy and paste for tracks and blocks (the BLOCK panel's TRK:/BLK: buttons, Amiga-x/c/v and
  Amiga-X/C/V) and for ranges (the RANGE panel's CUT, COPY, PASTE, PASTE SELECT and CLEAR)
- The BLOCK panel: NEW BLOCK, NEW HERE and their DEFs, LINES, EXPAND/SHRINK, inserting and deleting
  lines and tracks, highlight spacing, DELETE LAST/THIS, SPLIT and JOIN
- The RANGE panel's volume slides (SLIDE: VOL and Amiga+O) and chords (CHRD on the status bar or
  CHORD, with RST, and Shift+Return for holds on the last chord's tracks)
- The EDIT panel: track mutes, keypad maps (TRK ON/OFF, SEL.INSTR, MAP2), octaves, EDIT ON, SPC,
  SPACE=DEL and ADV. Shift+/ and Shift+* on the keypad are the Amiga's ( and )
- The TRANS panel: half step and octave transposes, changing and exchanging notes and instruments,
  deleting an instrument's notes, PLAY TRANSPOSE and TEXT
- Sequence editing: inserting and deleting entries and changing an entry's block
- Instruments: loading WAV, MP3, FLAC, IFF and raw samples (converted to 8-bit mono the way an
  Amiga plays them), saving them as raw, IFF or WAV, and their volume, transpose, finetune, hold
  and decay (0 to 99)
- The sample editor: ranges, zoom, cut, copy, paste, clear, reverse, mix, freehand drawing, play
  range and display, BUFFSIZE, loops (LOOP ON, S/E, the arrows and dragging the markers),
  PITCH/DEST, CHANGE RATE, OCT up and down, and a line showing the play position
- Quitting with Ctrl+Q, the close button or Cmd+Q asks first if there are unsaved changes
- On Windows the GUI opens without a console. Startup errors show in the app (Ctrl+` opens the
  debug console) and crashes are written to `crash.log` (see [docs/FILES.md](FILES.md))

**Beyond the original**

- Undo and redo in the block editor: Ctrl+Z, and Ctrl+Y or Ctrl+Shift+Z
- Rendering the song to WAV from the GUI
- VOL's OUTPUT: picking the sound device and mixing to mono
- Switching between PAL and NTSC with Ctrl+F12
- CRT style screen filters (Ctrl+F11): scanlines, chroma, VHS wobble, colour, curvature, vignette
  and noise, in any order and each with its own settings, and Toggle all
- All of these settings are remembered between runs in `config.toml` (see
  [docs/CONFIG.md](CONFIG.md))

**The command line tool (`mmd_cli`)**

`mmd_cli song.mmd1` opens a module in a prompt with these commands (`help` lists them):

- `inspect`, `blocks`, `block`, `sequence`, `instruments` and `palette` to look inside the module
- `play` to play it (`play -v 48` for a volume from 0 to 64)
- `record song out.wav` to render the song to WAV (`-s` for the sequence position to start from),
  or `record pattern 3 out.wav` for one block, with `-v` for the volume and `-r` for the sample
  rate
- `sample` and `wavexport` to look at and export an instrument's sample as WAV
- `rewrite` to write the module back out, a check that a module survives a round trip

`mmd_cli song.mmd1 --rewrite` does the rewrite without opening the prompt.

### Fixed

- Rendering the song to WAV no longer counts as saving it, so quitting, LOAD SONG and CLEAR ALL
  still ask about unsaved changes afterwards
- The gadget on the copyright bar asks about unsaved changes before quitting, like QUIT and Ctrl+Q

### What's different from the original

Things the real OctaMED Pro v4 has that this version doesn't, or does differently:

- No programmable keys yet: the EDIT panel's Shift+0 to 9, L.ALT, R.ALT and PICK: are ghosted.
  Right Alt is the Amiga key here, so R.ALT will need another key
- The volume command (0C) is the only sample command that plays. The others are kept in the song
  and saved but have no effect
- No SPREAD, SLIDE: 1 and 2 or NOTE ECHO on the RANGE panel yet (ghosted)
- Synth and hybrid sounds are loaded and kept, but don't play
- Four tracks only: the BLOCK panel's 8, 12 and 16 are ghosted, as there's no split channel mode or
  MIDI yet
- No MIDI in or out and no routing to audio interface outputs
- Songs are saved as MMD1 with instruments only. MMD0, and MMD1 without instruments, can be loaded
  but not saved
- ProTracker and SoundTracker modules can't be loaded
- The footer's Mem shows the song's chip memory and its size as a module, not the Amiga's memory
  left, as there's no machine memory setting yet
- Keys can't be remapped
- Undo only covers the block editor. Block list changes (new, insert, delete, split, join) can't be
  undone and clear the undo history
- Hold symbols (-|-) work, but command 08 (hold and decay) doesn't yet
- Not yet checked against the real OctaMED, so they may differ:
  - Whether tracks and blocks have separate copy buffers, and what PASTE and SWAP do when the
    buffer and the track or block differ in length, and whether a block PASTE takes on the
    buffer's size
  - Whether ranges share a buffer with tracks or blocks. Here they have their own
- Not in the original: undo, rendering to WAV, the output settings, the PAL/NTSC key and the screen
  filters (see Added)

### Testing it

This is a demo, and its point is to find where it doesn't behave like OctaMED Pro v4. The most
useful testing is side by side with the real thing:

1. **Get the real OctaMED running.** OctaMED Pro v4 on a real Amiga, or in an emulator such as
   WinUAE or FS-UAE with Kickstart 2.0 or later. That's your reference: when the two disagree, the
   real OctaMED is right, not this one.
2. **Do the same thing in both.** Load the same module, or make the same short song, and compare
   how it sounds and what the screen shows: notes, commands, holds, the sequence, instrument
   settings and the panels' numbers. Try the edges too: empty blocks, the first and last line,
   very short or very long samples, maximum and minimum values.
3. **Round-trip your songs.** Save a song here, open it in the real OctaMED, and check that it
   looks and plays the same, then save it there and open it here again. A song that doesn't
   survive the trip is a bug worth reporting.
4. **Compare the sound by ear, or better, by recording.** Render the song with `mmd_cli`'s
   `record song` or the GUI's render to WAV, and record the same song from the emulator. Timing,
   volume, pitch and loop differences show up clearly side by side.
5. **Try the ghosted features last.** Anything ghosted is known to be missing (see above), so it
   doesn't need a report.

**Reporting what you find.** Open an issue on
[GitHub](https://github.com/TheExiledCat/octamedic/issues/new/choose):

- Use the **bug report** template for crashes and for anything that behaves differently from the
  real OctaMED. Say what you did step by step, what OctaMEDIC did, and what the real OctaMED does
  instead. If you can, attach the module (no copyrighted samples, please) or WAV recordings of
  both.
- Say which system you're on, and whether it was the GUI or `mmd_cli`. If the GUI crashed, attach
  `crash.log` from the config folder: `%LOCALAPPDATA%\octamedic` on Windows, `~/.config/octamedic`
  on Linux, `~/Library/Application Support/octamedic` on macOS.
- One issue per problem, and check the open issues and the known issues below first.
- Ideas, and things the original does that you'd like next, go in a **feature request**.

### Known issues

- Low volume commands go silent when the track or master volume is below 64: `0C01` on a track at
  63 rounds down to nothing. What the real OctaMED does here still needs checking.
- Sample editor: REV over a range that crosses from one octave of a multi-octave sample into
  another scrambles the sample, even though its length stays the same. Edits that would change a
  multi-octave sample's length are turned down.
- macOS: double-clicking a module in Finder doesn't open it. Pass it with
  `open -a OctaMEDIC --args /path/to/song.mmd1` instead, with OctaMEDIC closed.
- The builds aren't signed or notarized, so Windows and macOS warn the first time they open (the
  README's installation steps say how to get past it).
