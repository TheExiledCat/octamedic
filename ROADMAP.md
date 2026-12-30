# Roadmap

What's done and what's left. The first part is OctaMED Pro v4 itself, the second is extras that
the original never had. A ticked box is finished.

## The OctaMED you know

### Songs
- [x] Load MMD0 and MMD1 modules, with notes, instruments and metadata
- [x] Save songs as MMD1 with instruments, loadable by the real OctaMED
- [x] Clear song, clear all, and a check for unsaved changes on quit
- [ ] Save as MMD0, and MMD1 without instruments
- [ ] Load and Save ProTracker and SoundTracker modules
- [ ] The song list screen (SLIST)

### Playback
- [x] Play and continue the song or the block, with tempo and the four Amiga channels
- [x] 5 to 8 channel songs, with split channels
- [x] The volume command (0C), read as hex or decimal, ignored once a hold has run out
- [x] Hold and decay, with -|- symbols
- [x] The low pass filter
- [x] Previews that don't disturb the song's tracks
- [ ] All Sample and Midi Commands
- [ ] Synth commands
- [ ] Playing synth and hybrid sounds (they're loaded and kept already)
- [ ] Machine memory as a setting, so the memory readout matches your Amiga

### Editing
- [x] The block editor: notes, instruments, commands, holds, highlights and octaves
- [x] Blocks of 4, 8, 12 and 16 tracks
- [x] Deleting and inserting notes, spaces and tracks
- [x] Ranges, and cut, copy and paste of tracks, blocks and ranges
- [x] The BLOCK panel, the TRANS panel and most of the EDIT panel
- [x] Chords, volume slides, track mutes and the keypad maps
- [x] Sequence editing
- [x] The keyboard shortcuts for panels (Ctrl+F1 to F10), octaves, play control and the sequence
      list
- [ ] The EDIT panel's programmable keys (Shift+0 to 9, L.ALT, R.ALT, PICK:). Right Alt is the
      Amiga key here, so R.ALT needs another key first
- [ ] The rest of the RANGE panel: spread, slide 1 and 2, and note echo
- [ ] Slide creation (Amiga+T and Amiga+Shift+T)
- [ ] The notation editor (low prio)
- [ ] Rest of the SMPED page: (FILT, BOOST, NOISE, ECHO etc.)

### Instruments
- [x] Load WAV, MP3, FLAC, IFF and raw samples
- [x] The sample editor: ranges, zoom, cut, copy, paste, reverse, mix, freehand, loops, pitch,
      rate change, and the play position line
- [x] Save instruments as raw, IFF or WAV
- [x] Volume, transpose, finetune, hold and decay
- [x] Sampling from a microphone or line input
- [ ] The synth editor

### MIDI
- [x] The MIDI page, with ports chosen by name
- [x] Notes in from a MIDI keyboard
- [x] Instrument channels, notes out, velocity from 0C
- [ ] Presets (the slider on the MIDI page doesn't do anything yet)
- [x] Start, continue, stop and the clock out, with SEND SYNC and the offset
- [ ] Following the clock that comes in (EXT SYNC is only a switch so far)
- [ ] Program changes and the controllers on the MIDI page
- [ ] Reset MIDI effects (Ctrl+Space)
- [ ] Routing tracks to audio interface outputs

### Known issues
- [ ] Low volume commands go silent when the track or master volume is below 64: `0C01` on a track
      at 63 rounds down to 0, because `OctamedicEngine::mixed_volume` divides twice with whole
      numbers. Check what the real OctaMED does before changing it
- [ ] Sample editor: REV over a range that crosses from one octave copy of a multi-octave sample
      into another scrambles the copies. Edits that change a multi-octave sample's length are
      already turned down
- [ ] Cut, copy, paste and swap on tracks, blocks and ranges still need checking against the real
      OctaMED: separate buffers, what happens when the lengths differ, and whether the range
      buffer is shared with the others

## Extras

### Done
- [x] Undo and redo in the block editor
- [x] Render the song to WAV, from the GUI and the command line
- [x] Output device and mix to mono, and the recording device
- [x] PAL and NTSC, saved between runs
- [x] CRT screen filters: scanlines, chroma, VHS wobble, colour, curvature, vignette and noise
- [x] Shortcuts you add to the file browser, and previews with their own volume
- [x] New folder, delete file and delete folder in the file browser
- [x] A browser that shows a big folder while it's still loading
- [x] Settings kept in `config.toml`
- [x] A software renderer for machines without a usable graphics card
- [x] `octamedic-configurer`, a terminal app for editing the settings
- [x] A profiler: `profile.txt` after each session, and a live frame timing box (Ctrl+Shift+F10)
- [x] Fullscreen (Alt+Enter), at a low video mode where the screen supports one

### To do
- [ ] Undo for block list changes (new, insert, delete, split, join)
- [ ] Remappable keys
- [ ] Moving entries in the sequence
- [ ] Configurable line highlights
- [ ] Typing instruments above 0V directly
- [ ] Any miscellanous remaining keybinds
- [ ] Rendering to MP3
- [ ] More settings
