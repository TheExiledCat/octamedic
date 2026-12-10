use octamedic_config::GraphicsBackend;
use octamedic_core::{
    devices::{self, AudioDevice},
    midi::{self, MidiDevice},
};

/// What this computer has to pick from.
#[derive(Clone, Debug, Default)]
pub struct Environment {
    pub backends: Vec<GraphicsBackend>,
    pub outputs: Vec<AudioDevice>,
    pub inputs: Vec<AudioDevice>,
    pub midi_inputs: Vec<MidiDevice>,
    pub midi_outputs: Vec<MidiDevice>,
}

impl Environment {
    // listing devices can print to the terminal, so this is done before the screen is taken over
    pub fn detect() -> Self {
        return Self {
            backends: backends_for(std::env::consts::OS),
            outputs: devices::output_devices(),
            inputs: devices::input_devices(),
            midi_inputs: midi::input_devices(),
            midi_outputs: midi::output_devices(),
        };
    }
}

/// The graphics backends that exist on an OS, a value of `std::env::consts::OS`.
pub fn backends_for(os: &str) -> Vec<GraphicsBackend> {
    let native = match os {
        "windows" => vec![
            GraphicsBackend::Vulkan,
            GraphicsBackend::Dx12,
            GraphicsBackend::Gl,
        ],
        "macos" => vec![GraphicsBackend::Metal],
        _ => vec![GraphicsBackend::Vulkan, GraphicsBackend::Gl],
    };
    let mut backends = vec![GraphicsBackend::Auto];
    backends.extend(native);
    backends.push(GraphicsBackend::Software);
    return backends;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_os_lists_its_own_backends() {
        use GraphicsBackend::*;
        assert_eq!(backends_for("windows"), [Auto, Vulkan, Dx12, Gl, Software]);
        assert_eq!(backends_for("macos"), [Auto, Metal, Software]);
        assert_eq!(backends_for("linux"), [Auto, Vulkan, Gl, Software]);
    }
}
