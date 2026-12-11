use std::path::PathBuf;

use thiserror::Error;
use wave_plugin_windows::WindowError;

/// Everything that can go wrong when loading or hosting a CLAP plugin.
#[derive(Debug, Error)]
pub enum ClapError {
    #[error("could not find executable inside CLAP bundle `{path}` (looked in {looked_in})")]
    NoBinary { path: PathBuf, looked_in: String },

    #[error("could not load CLAP module `{path}`: {message}")]
    Load { path: PathBuf, message: String },

    #[error("CLAP module `{path}` does not export `clap_entry`")]
    MissingEntry { path: PathBuf },

    #[error("CLAP module `{path}` returned a null or unsupported plugin factory")]
    NoFactory { path: PathBuf },

    #[error("CLAP plugin `{id}` not found in `{path}`")]
    PluginNotFound { path: PathBuf, id: String },

    #[error("CLAP plugin `{id}` failed during `{step}`")]
    PluginCall { id: String, step: &'static str },

    #[error("CLAP plugin `{id}` rejected state: {message}")]
    State { id: String, message: String },

    #[error("this plugin has no graphical editor")]
    NoEditor,

    #[error("this plugin's editor does not support {api}")]
    UnsupportedEditorApi { api: &'static str },

    #[error("plugin window: {0}")]
    Window(#[from] WindowError),

    #[error("editor calls must happen on the UI thread")]
    WrongThread,

    #[error("CLAP plugin has no audio output ports")]
    NoAudioOutput,

    #[error("unknown parameter id {0}")]
    UnknownParam(u32),
}
