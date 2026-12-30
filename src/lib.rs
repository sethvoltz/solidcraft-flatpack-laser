//! Flatpack: a SolidCraft exporter that lays finished parts flat for a laser cutter.

pub mod export;
pub mod geometry;
pub mod label;
pub mod path;
pub mod record;
pub mod sets;
pub mod sheet;

#[cfg(target_arch = "wasm32")]
mod plugin {
    use crate::export::{Failure, dialog, export};

    // SolidCraft's file has no world for an exporter with a dialog hook.
    wit_bindgen::generate!({
        path: "wit",
        inline: "package flatpack:plugin; world flatpack { include craft:plugin/exporter-plugin@0.2.0; export craft:plugin/dialog-provider@0.2.0; }",
        world: "flatpack:plugin/flatpack",
        generate_all,
    });
    use craft::plugin::{clock, commands, types::PluginError};

    struct Flatpack;

    impl exports::craft::plugin::formats_provider::Guest for Flatpack {
        fn export_file(_slot: String, options: String) -> Result<Vec<u8>, PluginError> {
            export(&options, clock::now(), &mut run).map(String::into_bytes).map_err(error)
        }
    }

    impl exports::craft::plugin::dialog_provider::Guest for Flatpack {
        fn update_fields(_entry: String, _values: String) -> Result<String, PluginError> {
            dialog(&mut run).map_err(error)
        }
    }

    fn run(command: &str, args: serde_json::Value) -> Result<String, PluginError> {
        commands::run(command, &args.to_string())
    }
    fn error(failure: Failure<PluginError>) -> PluginError {
        match failure {
            Failure::Host(error) => error,
            Failure::Message(text) => PluginError::Unsupported(text),
        }
    }

    export!(Flatpack);
}
