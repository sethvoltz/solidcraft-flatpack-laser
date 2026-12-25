//! Laser SVG: a SolidCraft exporter that lays finished parts flat for a laser cutter.

pub mod export;
pub mod geometry;
pub mod path;
pub mod sheet;

#[cfg(target_arch = "wasm32")]
mod plugin {
    use crate::export::{Failure, export};

    wit_bindgen::generate!({ path: "wit", world: "exporter-plugin" });
    use craft::plugin::{commands, types::PluginError};

    struct LaserSvg;

    impl exports::craft::plugin::formats_provider::Guest for LaserSvg {
        fn export_file(_slot: String, options: String) -> Result<Vec<u8>, PluginError> {
            match export(&options, &mut |command, args| commands::run(command, &args.to_string())) {
                Ok(svg) => Ok(svg.into_bytes()),
                Err(Failure::Host(error)) => Err(error),
                Err(Failure::Message(text)) => Err(PluginError::Unsupported(text)),
            }
        }
    }

    export!(LaserSvg);
}
