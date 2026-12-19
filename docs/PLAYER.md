# How the player works

The player tries to sound like an Amiga running OctaMED v4. Ticks come from the same timer counts
the original uses, and the sound comes from a model of Paula, the Amiga's sound chip, written to
in the same order the original player writes to it.

The path a song takes:

```
.mmd file -> mmd::mmd::parser -> OctamedMMD (the file as stored)
          -> from_module()        -> OctamedicProject (songs, patterns, instruments)
          -> EngineHandle         -> EngineCommands to the audio thread
          -> OctamedicEngine::process() -> Paula writes -> PaulaRenderer -> audio
```

`mmd` only knows the file format. The engine lives in the audio callback and the UI never
touches it: it sends `EngineCommand`s through an `EngineHandle` (play, stop, a changed pattern, a
new tempo) and reads the position back from `EngineStatus`. Patterns are shared as `Arc`s, so
editing one while it plays makes a copy.

In the code, `octamedic_core::amiga` is the hardware (Paula, the PAL/NTSC clocks, the 68000's
`DIVU`) and `octamedic_core::engine` is what OctaMED does with it.

## Paula

Paula has four channels, each playing 8-bit signed samples out of chip memory by DMA, so the CPU
doesn't copy anything. It just sets a few registers per channel: `AUDxLC` (where the sample range
starts), `AUDxLEN` (its length in words), `AUDxPER` (the period), `AUDxVOL` (0 to 64, linear), and
the channel's bit in `DMACON` to turn it on or off.

A channel plays `clock / period` bytes a second. The clock is 3,546,895 Hz on PAL and 3,579,545 Hz
on NTSC, so a lower period is a higher note. There's no interpolation, each byte is just held
until the next, and that's where the gritty aliased Amiga sound comes from.

(A "sample range" here is just a start and length in sample memory, nothing to do with OctaMED's
blocks.)

The location and length registers are latched. When DMA turns on, Paula copies them into its own
counters and plays that range. After that you can write new values without disturbing anything,
and when the range runs out Paula picks up whatever is in the registers then and keeps going with
no gap. So to play a note the player:

1. turns the channel's DMA off,
2. sets the range to the whole sample, up to the end of its loop,
3. sets period and volume,
4. turns DMA on,
5. straight away sets the next range: the loop, or a tiny silent range if the sample doesn't loop.

Paula plays the sample once, then repeats the second range forever. That's looping (or silence for
one-shots). DMA off stops the channel immediately.

## Timing

The player doesn't count samples, it runs off a CIA timer interrupt. The timer counts down from
the timer count at the E-clock rate (CPU clock / 10: 709,379 Hz PAL, 715,909 Hz NTSC), so a tick
is `timer count / E-clock` seconds. The tempo is just which count gets loaded.

In tempo mode, tempos 1 to 10 come from a fixed table so they match old SoundTracker speeds (it
has a weird dip at 9), and higher tempos use `470000 / tempo`. One interrupt is one tick.

In BPM mode the count is `1773447 / (BPM x lines per beat)` on PAL (`1789772` on NTSC) and a tick
is every 4th interrupt.

Both are done with `DIVU`, which gives a 16-bit result. If the answer doesn't fit it overflows and
the player ends up with the dividend's low word, so very slow tempos wrap around. We copy that on
purpose.

A row is `ticks per line` ticks. Notes start on the first tick; the rest are for effects like
slides and arpeggios, later.

## The engine

`OctamedicEngine::process` fills each buffer the callback asks for. It works out how many output
frames a tick is (`sample rate x tick seconds`), renders up to the next tick, runs it, and so on.
The leftover fraction of a frame carries over, so the tempo doesn't drift. Ticks go on while the
song is stopped, they just don't play rows, so notes played from the keyboard hold and decay too.

On a row's first tick each track with a note triggers it. A track with only an instrument number
remembers it for its next note, like the original.

A note's pitch is note + instrument transpose + song transpose, added as bytes, so big transposes
wrap like on the Amiga. That indexes a period table from C-1 to B-3, and the instrument's finetune
(-8 to 7) picks one of 16 tables, the same ones ProTracker has. Notes below C-1 go up an octave at
a time until they fit, notes far above drop an octave once, and anything still above B-3 plays in
B-3's octave. That's for plain samples; instruments with extra octaves look periods up
differently.

Volume is the instrument's volume scaled by track volume and song master volume (each out of 64).
The listener's output volume comes after that and isn't part of the song.

Previews (the sample import dialog's and the sample editor's) play on a channel of their own past
the tracks, in the middle of the stereo picture, so they never touch a track's hold, volume or
instrument.

Muting a track (one of the song's 16) drops its `PaulaWrite`s before they reach the renderer, and
cuts whatever it was playing. Everything else carries on as normal, so it picks up with the right
instrument when it's unmuted. Mutes aren't saved with the song.

The engine never makes sound itself. Everything it does to a channel is a `PaulaWrite` (period,
volume, sample range, DMA on/off) in the order of the steps above, sent to a `Renderer`. That way
you can log the writes per tick and compare them with the original player without listening, and
another renderer (like the mixer for 5 to 8 channel songs, once it exists) can go behind the same
engine.

`PaulaRenderer` is the Paula one: DMA on starts the latched range, the latch is picked up when a
range ends, DMA off silences the channel. The output runs at the sound card's rate, not Paula's,
so each output frame is the average of the bytes played during it, weighted by how long each was
held. You keep the held-byte sound without extra aliasing from the resampling. In stereo the
channels go left, right, right, left like Paula's (the tracks past 4 repeat that), and the preview
channel goes in the middle (`PaulaRenderer::centre_channel`). With mono on (`EngineCommand::SetMono`)
each frame's left and right become their average after rendering, the same as Paula's mono mix, so
a track panned to one side comes out of both at half.

`EngineHandle::spawn` opens the device with the id it's given (from `output_devices`), or the
default one.

The "LED" filter (`amiga/filter.rs`) goes over the whole mix. On the real thing it's a 2-pole
Sallen-Key low-pass that the power LED bit switches; from the board's component values it comes out
at about 3.1kHz with a Q of 0.66, so close to Butterworth but not quite. It's a biquad here, made
with the bilinear transform. `EngineCommand::SetFilter` switches it, and `load_song` sets it from
the song's filter flag. It keeps running while off, so switching it doesn't click.

16-bit and stereo samples become 8-bit mono at load time, since that's all Paula plays.

Multi-octave samples (MMD instrument types 1 to 6, and IFF 8SVX files with more than one octave)
play the octave copy and period the tables in [FILES.md](FILES.md) pick for each note
(`period::sample_note`), and `OctamedicSample::octave_copy` finds that copy and its loop in the
data. ExtSample (type 7) plays two octaves under the table. The 16-bit wrap on very long copies
isn't copied.

## Hold and decay

An instrument's HLD: is how many ticks each note plays, and DEC: how fast it fades after that: the
decay comes off the note's volume (0 to 64) every tick, and a decay of 0 drops it to nothing at
once. The channel isn't switched off, it just plays on at volume 0. Instruments with a hold of 0
ignore all of this. Both go from 0 to 99, the two digits OctaMED's boxes take, and bigger values in
a module or synth sound load as 99.

A hold symbol, `-|-`, is a cell with an instrument but no note (Enter in the editor). It keeps a
note going: while the *next* line has one, the hold doesn't count down. So hold 4 then two `-|-`
lines at 6 ticks a line is 6 + 6 + 4 ticks. Like the original, it doesn't look into the next block,
and once the decay has started nothing can stop it. A hold symbol also puts the track's volume
back to the instrument's, so one after a decayed note brings it back at full volume.

Only a note with an instrument number starts a new hold and resets the volume. One without
carries on with the track's hold and volume, so after a note has decayed away, a note with no
instrument number is silent. That's what MED does.

These details come from libxmp's MED player (`src/med_extras.c`), checked against the manual's
examples.

## Effects

Every command is in the tables in `data/command.rs`: `EFFECTS` for commands 00 to 1F and
`MISC_EFFECTS` for the arguments of command 0F. Each entry has the name, argument notation (`xx`
or `xy`) and description for sampled tracks and for MIDI tracks, which a help screen can list, and
an action for what the engine does with it, or none while the command isn't played yet.

On a line's first tick `play_row` looks the command up with `actions`, plays the note, then
`run_effects` runs the actions. They run again on every later tick of the line, with the tick
number, so each action decides which ticks it acts on. The sampled action acts on the track's
sample voice and the MIDI action on its MIDI note, so a command can have both.

0C sets the track's volume, read as hex or as two decimal digits depending on the song's VOL HEX/DEC
setting, and capped at 64. It's the same volume decay fades, and like MED it lasts until the track's
next note with an instrument number, a hold symbol, or stop. A 0C on a note's or a `-|-`'s line wins
over the reset those do, and the footer's meters show the note at the volume it sets. Once a hold
has run out the note is over, so a volume command after that does nothing until a note or `-|-`
starts the track again.

On a MIDI instrument's note the 0C on the same line is the note's velocity instead (0 to 64 scaled
to 1 to 127, since velocity 0 would be a note off). It does nothing on a line without a note, as in
OctaMED. A note with no instrument number uses the track's volume.

Clicking HEX or DEC only changes how volume commands are read, so a song's volume commands play
differently. With Shift held, every volume command in the song is rewritten as well so it plays the
same as before (decimal 40 becomes hex 28), like OctaMED. `volume_from_argument` and
`volume_argument` in `data/volume.rs` go between the two.

01 lowers the track's period by xx on every tick of the line but the first, down to 113, which
raises the pitch. 00 does nothing. On a MIDI instrument it raises the pitch bender by 8 times xx a
tick instead, up to the 14 bit maximum, and sends it on the instrument's channel. A new note doesn't
reset the bender, 01 with 00 on a line's first tick does.

02 is the same the other way: it raises the period down to 856, or lowers the pitch bender down to
nothing.

03 slides the period toward the line's note, xx periods a tick, and stops exactly on it. The note
isn't played: it only sets the target, worked out like a normal note with the track's instrument.
xx of 00 uses the last speed, and a line with no note goes on toward the target it has. Nothing
happens before the track has played a note, and a new note drops the target. On a MIDI instrument
03 is the absolute pitch bender instead, signed, 80 lowest, 00 centre and 7F highest, sent on the
line's first tick, and the line's note plays as usual.

09 sets the ticks per line, from 01 to 20 in hex, and ignores other values. It changes the engine's
tempo only. The tempo shown in the play panel is the song's and doesn't follow it, and the next
tempo change from the panel replaces it.

0D slides the volume, x up or y down, on every tick but the first, between 0 and 64. When x isn't
0 only the crescendo happens. It's the same volume decay fades, so once a hold has run out it does
nothing. On a MIDI instrument 0D sends channel pressure instead, 00 to 7F, on the instrument's
channel.

0FF8 turns the low-pass filter off and 0FF9 on. Like 09 it changes the engine only, so the FILTER button in
the play panel keeps showing the song's setting.

0FFD sets the pitch to the line's note at once, without playing it, so the sample goes on from where
it is. It also sets the portamento target. It does nothing without a note, or before the track has
played one.

0FFF stops the track's note: the sample's DMA goes off and a MIDI instrument sends its note off.

0FFE stops the song once its line has played, the same as the stop button.

19 starts the sample xx times 256 bytes in, on a line with a note. The offset counts from the start
of the octave copy the note plays, and the loop stays as it is. An offset past the end of what
plays leaves only silence.

## Not done yet

- Effects without an action in the tables.
- The A500's fixed RC low-pass (about 4.4kHz, always on, unlike the LED filter).
- Paula can't fetch faster than a period of about 124 allows, the renderer doesn't limit that.
- Synth instruments. MIDI instruments send their notes, with start, continue, stop and the clock
  (24 pulses a beat), but program changes, controllers and system exclusive messages aren't sent,
  and nothing follows an incoming clock (EXT SYNC is only a switch).
- Command 08, which sets hold and decay for one note (left digit decay, right digit hold).
- A note on a line followed by a tone portamento (03) also keeps its hold going in OctaMED, once
  commands exist.
