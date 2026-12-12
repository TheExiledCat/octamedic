use octamedic_core::{
    devices::{self, AudioDevice},
    midi::{self, MidiDevice},
};

/// What this computer has to pick from.
#[derive(Clone, Debug, Default)]
pub struct Environment {
    pub outputs: Vec<AudioDevice>,
    pub inputs: Vec<AudioDevice>,
    pub midi_inputs: Vec<MidiDevice>,
    pub midi_outputs: Vec<MidiDevice>,
}

impl Environment {
    // listing devices can print to the terminal, so this is done before the screen is taken over
    pub fn detect() -> Self {
        return Self {
            outputs: devices::output_devices(),
            inputs: devices::input_devices(),
            midi_inputs: midi::input_devices(),
            midi_outputs: midi::output_devices(),
        };
    }
}
