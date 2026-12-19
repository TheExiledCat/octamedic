#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CommandId(pub u8);

pub const SET_VOLUME: u8 = 0x0C;
pub const MISC: u8 = 0x0F;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Argument {
    Xx,
    Xy,
    Fixed(&'static str),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SampledAction {
    SetVolume,
    SlideUp,
    SlideDown,
    Portamento,
    SecondaryTempo,
    VolumeSlide,
    SampleOffset,
    FilterOff,
    FilterOn,
    SetPitch,
    StopSong,
    StopNote,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MidiAction {
    SetVelocity,
    BenderUp,
    BenderDown,
    SetBender,
    ChannelPressure,
    StopNote,
}

#[derive(Clone, Copy, Debug)]
pub struct Effect<Action: 'static> {
    pub name: &'static str,
    pub argument: Argument,
    pub description: &'static str,
    pub action: Option<Action>,
}

#[derive(Clone, Copy, Debug)]
pub struct EffectInfo {
    pub id: u8,
    pub sampled: Option<Effect<SampledAction>>,
    pub midi: Option<Effect<MidiAction>>,
}

#[derive(Clone, Copy, Debug)]
pub struct MiscInfo {
    pub first: u8,
    pub last: u8,
    pub sampled: Option<Effect<SampledAction>>,
    pub midi: Option<Effect<MidiAction>>,
}

impl MiscInfo {
    pub fn contains(&self, argument: u8) -> bool {
        return (self.first..=self.last).contains(&argument);
    }
}

const fn effect<Action>(
    name: &'static str,
    argument: Argument,
    description: &'static str,
    action: Option<Action>,
) -> Option<Effect<Action>> {
    return Some(Effect {
        name,
        argument,
        description,
        action,
    });
}

const fn info(
    id: u8,
    sampled: Option<Effect<SampledAction>>,
    midi: Option<Effect<MidiAction>>,
) -> EffectInfo {
    return EffectInfo { id, sampled, midi };
}

const fn misc(
    first: u8,
    last: u8,
    sampled: Option<Effect<SampledAction>>,
    midi: Option<Effect<MidiAction>>,
) -> MiscInfo {
    return MiscInfo {
        first,
        last,
        sampled,
        midi,
    };
}

use Argument::{Fixed, Xx, Xy};
use MidiAction as M;
use SampledAction as S;

pub const EFFECTS: &[EffectInfo] = &[
    info(
        0x00,
        // not implemented
        effect(
            "Arpeggio",
            Xy,
            "Cycles the note between the note, x and y half steps above it.",
            None,
        ),
        // not implemented
        effect(
            "Controller value",
            Xx,
            "Sets the controller chosen with command 05. 80 sets it to 0, 00 does nothing.",
            None,
        ),
    ),
    info(
        0x01,
        effect(
            "Slide up",
            Xx,
            "Lowers the period by xx on every tick after the first.",
            Some(S::SlideUp),
        ),
        effect(
            "Pitch bender up",
            Xx,
            "Raises the pitch bender by 8 times xx on every tick after the first. 00 resets it.",
            Some(M::BenderUp),
        ),
    ),
    info(
        0x02,
        effect(
            "Slide down",
            Xx,
            "Raises the period by xx on every tick after the first.",
            Some(S::SlideDown),
        ),
        effect(
            "Pitch bender down",
            Xx,
            "Lowers the pitch bender by 8 times xx on every tick after the first. 00 resets it.",
            Some(M::BenderDown),
        ),
    ),
    info(
        0x03,
        effect(
            "Portamento",
            Xx,
            "Slides to the line's note without playing it, xx periods a tick. 00 keeps the last speed.",
            Some(S::Portamento),
        ),
        effect(
            "Set pitch bender",
            Xx,
            "Sets the pitch bender to a signed value, 80 lowest, 00 centre, 7F highest.",
            Some(M::SetBender),
        ),
    ),
    info(
        0x04,
        // not implemented
        effect(
            "Vibrato",
            Xy,
            "Wobbles the pitch at speed x and depth y. 00 keeps the last values.",
            None,
        ),
        // not implemented
        effect(
            "Modulation wheel",
            Xx,
            "Sets the modulation wheel, 00 to 7F.",
            None,
        ),
    ),
    info(
        0x05,
        // not implemented
        effect(
            "Slide and fade",
            Xx,
            "Portamento 00 together with a volume slide of xx.",
            None,
        ),
        // not implemented
        effect(
            "Controller number",
            Xx,
            "Picks the controller command 00 sets, 00 to 7F.",
            None,
        ),
    ),
    info(
        0x06,
        // not implemented
        effect(
            "Vibrato and fade",
            Xx,
            "Vibrato 00 together with a volume slide of xx.",
            None,
        ),
        None,
    ),
    info(
        0x07,
        // not implemented
        effect(
            "Tremolo",
            Xy,
            "Wobbles the volume at speed x and depth y.",
            None,
        ),
        None,
    ),
    info(
        0x08,
        // not implemented
        effect(
            "Hold and decay",
            Xy,
            "On a note's line, x is the decay and y the hold.",
            None,
        ),
        // not implemented
        effect(
            "Hold",
            Xy,
            "On a note's line, y is the hold. Decay is ignored.",
            None,
        ),
    ),
    info(
        0x09,
        effect(
            "Secondary tempo",
            Xx,
            "Sets the ticks per line, 01 to 20.",
            Some(S::SecondaryTempo),
        ),
        None,
    ),
    info(
        0x0A,
        None,
        // not implemented
        effect(
            "Polyphonic aftertouch",
            Xx,
            "Sets the aftertouch of the latest note, 00 to 7F.",
            None,
        ),
    ),
    info(
        0x0B,
        // not implemented
        effect(
            "Position jump",
            Xx,
            "Jumps to play sequence entry xx.",
            None,
        ),
        None,
    ),
    info(
        SET_VOLUME,
        effect(
            "Set volume",
            Xx,
            "Sets the track's volume, read as hex or decimal by the song's setting.",
            Some(S::SetVolume),
        ),
        effect(
            "Note velocity",
            Xx,
            "On a note's line, sets the velocity, with the volume's 0 to 64 scaled to 0 to 127.",
            Some(M::SetVelocity),
        ),
    ),
    info(
        0x0D,
        effect(
            "Volume slide",
            Xy,
            "Raises the volume by x, or if x is 0 lowers it by y, on every tick after the first.",
            Some(S::VolumeSlide),
        ),
        effect(
            "Channel pressure",
            Xx,
            "Sends channel aftertouch on the track's last channel, 00 to 7F.",
            Some(M::ChannelPressure),
        ),
    ),
    info(
        0x0E,
        // not implemented
        effect(
            "Synth jump",
            Xx,
            "Jumps to line xx of a synth or hybrid instrument's waveform sequence.",
            None,
        ),
        // not implemented
        effect(
            "Pan control",
            Xx,
            "Sets the pan, 00 left to 7F right.",
            None,
        ),
    ),
    info(
        MISC,
        // dispatches on the argument, see MISC_EFFECTS
        effect(
            "Miscellaneous",
            Xx,
            "The argument picks the effect, see the miscellaneous table.",
            None,
        ),
        // dispatches on the argument, see MISC_EFFECTS
        effect(
            "Miscellaneous",
            Xx,
            "The argument picks the effect, see the miscellaneous table.",
            None,
        ),
    ),
    info(
        0x10,
        None,
        // not implemented
        effect(
            "Send MIDI message",
            Xx,
            "Sends message number xx from the message editor, counting from 0.",
            None,
        ),
    ),
    info(
        0x11,
        // not implemented
        effect(
            "Fine slide up",
            Xx,
            "Lowers the period by xx once, on this line's note.",
            None,
        ),
        None,
    ),
    info(
        0x12,
        // not implemented
        effect(
            "Fine slide down",
            Xx,
            "Raises the period by xx once, on this line's note.",
            None,
        ),
        None,
    ),
    info(
        0x14,
        // not implemented
        effect("Fine vibrato", Xy, "Vibrato with half the depth.", None),
        None,
    ),
    info(
        0x15,
        // not implemented
        effect(
            "Set finetune",
            Xx,
            "Overrides the instrument's finetune for this note, F8 (-8) to 07.",
            None,
        ),
        None,
    ),
    info(
        0x16,
        // not implemented
        effect(
            "Loop",
            Xx,
            "00 marks the start of a loop, a later xx repeats back to it xx times.",
            None,
        ),
        None,
    ),
    info(
        0x18,
        // not implemented
        effect("Stop note", Xx, "Sets the volume to 0 on tick xx.", None),
        // not implemented
        effect("Stop note", Xx, "Ends the note on tick xx.", None),
    ),
    info(
        0x19,
        effect(
            "Sample offset",
            Xx,
            "Starts the sample xx times 256 bytes in.",
            Some(S::SampleOffset),
        ),
        None,
    ),
    info(
        0x1A,
        // not implemented
        effect("Fine volume up", Xx, "Raises the volume by xx once.", None),
        None,
    ),
    info(
        0x1B,
        // not implemented
        effect(
            "Fine volume down",
            Xx,
            "Lowers the volume by xx once.",
            None,
        ),
        None,
    ),
    info(
        0x1C,
        None,
        // not implemented
        effect(
            "Change MIDI preset",
            Xx,
            "Changes the preset of the track's instrument.",
            None,
        ),
    ),
    info(
        0x1D,
        // not implemented
        effect(
            "Jump to next block",
            Xx,
            "Goes to the next play sequence entry, starting on line xx in hex.",
            None,
        ),
        None,
    ),
    info(
        0x1E,
        // not implemented
        effect(
            "Play line x times",
            Xx,
            "Plays the line xx times over, repeating commands but not notes.",
            None,
        ),
        None,
    ),
    info(
        0x1F,
        // not implemented
        effect(
            "Note delay and retrigger",
            Xy,
            "Delays the note by x ticks and retriggers it every y ticks.",
            None,
        ),
        None,
    ),
];

pub const MISC_EFFECTS: &[MiscInfo] = &[
    misc(
        0x00,
        0x00,
        // not implemented
        effect(
            "Next block",
            Fixed("00"),
            "Jumps to the next entry of the play sequence at once.",
            None,
        ),
        None,
    ),
    misc(
        0x01,
        0xF0,
        // not implemented
        effect(
            "Primary tempo",
            Xx,
            "Sets the primary tempo, 01 to F0.",
            None,
        ),
        None,
    ),
    misc(
        0xF1,
        0xF1,
        // not implemented
        effect(
            "Play note twice",
            Fixed("F1"),
            "Plays the note again halfway through the line.",
            None,
        ),
        None,
    ),
    misc(
        0xF2,
        0xF2,
        // not implemented
        effect(
            "Delay note",
            Fixed("F2"),
            "Plays the note halfway through the line.",
            None,
        ),
        None,
    ),
    misc(
        0xF3,
        0xF3,
        // not implemented
        effect(
            "Play note three times",
            Fixed("F3"),
            "Plays the note again at a third and two thirds of the line.",
            None,
        ),
        None,
    ),
    misc(
        0xF8,
        0xF8,
        effect(
            "Filter off",
            Fixed("F8"),
            "Turns the low-pass filter off.",
            Some(S::FilterOff),
        ),
        None,
    ),
    misc(
        0xF9,
        0xF9,
        effect(
            "Filter on",
            Fixed("F9"),
            "Turns the low-pass filter on.",
            Some(S::FilterOn),
        ),
        None,
    ),
    misc(
        0xFA,
        0xFA,
        None,
        // not implemented
        effect(
            "Hold pedal on",
            Fixed("FA"),
            "Sends a hold pedal on message.",
            None,
        ),
    ),
    misc(
        0xFB,
        0xFB,
        None,
        // not implemented
        effect(
            "Hold pedal off",
            Fixed("FB"),
            "Sends a hold pedal off message.",
            None,
        ),
    ),
    misc(
        0xFD,
        0xFD,
        effect(
            "Set pitch",
            Fixed("FD"),
            "Sets the pitch to the line's note without playing it.",
            Some(S::SetPitch),
        ),
        None,
    ),
    misc(
        0xFE,
        0xFE,
        effect(
            "Stop song",
            Fixed("FE"),
            "Stops the song.",
            Some(S::StopSong),
        ),
        None,
    ),
    misc(
        0xFF,
        0xFF,
        effect(
            "Stop note",
            Fixed("FF"),
            "Ends the note on the track.",
            Some(S::StopNote),
        ),
        effect(
            "Stop note",
            Fixed("FF"),
            "Ends the note on the track.",
            Some(M::StopNote),
        ),
    ),
];

pub fn effect_info(id: u8) -> Option<&'static EffectInfo> {
    return EFFECTS.iter().find(|info| info.id == id);
}

pub fn misc_info(argument: u8) -> Option<&'static MiscInfo> {
    return MISC_EFFECTS.iter().find(|info| info.contains(argument));
}

/// What a command does on a sampled and on a MIDI track.
pub fn actions(id: u8, argument: u8) -> (Option<SampledAction>, Option<MidiAction>) {
    let (sampled, midi) = if id == MISC {
        let Some(info) = misc_info(argument) else {
            return (None, None);
        };
        (info.sampled, info.midi)
    } else {
        let Some(info) = effect_info(id) else {
            return (None, None);
        };
        (info.sampled, info.midi)
    };
    return (
        sampled.and_then(|effect| effect.action),
        midi.and_then(|effect| effect.action),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLED_ACTIONS: &[SampledAction] = &[
        S::SetVolume,
        S::SlideUp,
        S::SlideDown,
        S::Portamento,
        S::SecondaryTempo,
        S::VolumeSlide,
        S::SampleOffset,
        S::FilterOff,
        S::FilterOn,
        S::SetPitch,
        S::StopSong,
        S::StopNote,
    ];

    const MIDI_ACTIONS: &[MidiAction] = &[
        M::SetVelocity,
        M::BenderUp,
        M::BenderDown,
        M::SetBender,
        M::ChannelPressure,
        M::StopNote,
    ];

    fn sampled_effects() -> Vec<Effect<SampledAction>> {
        let from_effects = EFFECTS.iter().filter_map(|info| info.sampled);
        let from_misc = MISC_EFFECTS.iter().filter_map(|info| info.sampled);
        return from_effects.chain(from_misc).collect();
    }

    fn midi_effects() -> Vec<Effect<MidiAction>> {
        let from_effects = EFFECTS.iter().filter_map(|info| info.midi);
        let from_misc = MISC_EFFECTS.iter().filter_map(|info| info.midi);
        return from_effects.chain(from_misc).collect();
    }

    #[test]
    fn ids_are_unique() {
        for (index, info) in EFFECTS.iter().enumerate() {
            assert!(
                EFFECTS[index + 1..].iter().all(|other| other.id != info.id),
                "{:02X}",
                info.id
            );
        }
    }

    #[test]
    fn misc_arguments_dont_overlap() {
        for (index, info) in MISC_EFFECTS.iter().enumerate() {
            assert!(info.first <= info.last);
            for other in &MISC_EFFECTS[index + 1..] {
                assert!(other.first > info.last || other.last < info.first);
            }
        }
    }

    #[test]
    fn names_and_descriptions_are_filled_in() {
        for effect in sampled_effects() {
            assert!(!effect.name.is_empty() && !effect.description.is_empty());
        }
        for effect in midi_effects() {
            assert!(!effect.name.is_empty() && !effect.description.is_empty());
        }
        assert!(
            EFFECTS
                .iter()
                .all(|info| info.sampled.is_some() || info.midi.is_some())
        );
    }

    #[test]
    fn every_action_is_in_the_tables() {
        let sampled: Vec<_> = sampled_effects().iter().filter_map(|e| e.action).collect();
        for action in SAMPLED_ACTIONS.iter().copied() {
            assert!(sampled.contains(&action), "{action:?}");
        }
        let midi: Vec<_> = midi_effects().iter().filter_map(|e| e.action).collect();
        for action in MIDI_ACTIONS.iter().copied() {
            assert!(midi.contains(&action), "{action:?}");
        }
    }

    #[test]
    fn unknown_commands_resolve_to_nothing() {
        assert_eq!(actions(MISC, 0x05), (None, None));
        assert_eq!(actions(0x00, 0x47), (None, None));
        assert_eq!(actions(0x7F, 0), (None, None));
    }
}
