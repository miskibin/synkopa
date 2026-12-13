//! The plugin host process's side of "Run in a separate process": Synkopa's executable,
//! started with `WAVE_SCAN_WORKER=plugin-host`, loads one VST3, CLAP or LV2 plugin with the
//! same format hosts Synkopa uses in-process and serves it to the parent
//! (`wave_plugin_sandbox::serve_if_requested`).

use std::sync::Once;

use wave_engine::PluginRef;
use wave_plugin_sandbox::{Audio, Control, Loaded, OpenSpec};

/// **Call first in `main`.** In a plugin host process this serves the parent and exits.
pub fn run_if_requested() {
    wave_plugin_sandbox::serve_if_requested(open, idle);
}

/// Plugin UI-thread work (VST3, CLAP) runs on this process's main thread, where `open` runs:
/// what a plugin posts from its audio thread is queued there, never run on the audio thread.
fn install_executors() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        wave_vst3::set_main_thread_executor(|job| {
            wave_plugin_sandbox::post_to_main(job);
        });
        wave_clap::set_main_thread_executor(|job| {
            wave_plugin_sandbox::post_to_main(job);
        });
    });
}

fn open(spec: &OpenSpec, state: Option<&[u8]>) -> Result<Loaded, String> {
    install_executors();
    let (sr, max_block) = (spec.sample_rate, spec.max_block.max(1) as usize);
    let named = |e: String| format!("{}: {e}", spec.name);
    match (spec.format.as_str(), spec.instrument) {
        (PluginRef::VST3, false) => {
            let (p, h) = wave_vst3::instantiate(&spec.path, &spec.cid, state, sr, max_block).map_err(|e| named(e.to_string()))?;
            Ok(Loaded { audio: Audio::Effect(p), control: Box::new(Vst3(h)) })
        }
        (PluginRef::VST3, true) => {
            let (i, h) = wave_vst3::instantiate_instrument(&spec.path, &spec.cid, state, sr, max_block, spec.offline)
                .map_err(|e| named(e.to_string()))?;
            Ok(Loaded { audio: Audio::Instrument(i), control: Box::new(Vst3(h)) })
        }
        (PluginRef::CLAP, false) => {
            let (p, h) = wave_clap::instantiate(&spec.path, &spec.cid, state, sr, max_block).map_err(|e| named(e.to_string()))?;
            Ok(Loaded { audio: Audio::Effect(p), control: Box::new(Clap(h)) })
        }
        (PluginRef::CLAP, true) => {
            let (i, h) =
                wave_clap::instantiate_instrument(&spec.path, &spec.cid, state, sr, max_block).map_err(|e| named(e.to_string()))?;
            Ok(Loaded { audio: Audio::Instrument(i), control: Box::new(Clap(h)) })
        }
        (PluginRef::LV2, false) => {
            let (p, h) = wave_lv2::instantiate(&spec.cid, state, sr, max_block).map_err(named)?;
            Ok(Loaded { audio: Audio::Effect(p), control: Box::new(Lv2(h)) })
        }
        (f, inst) => Err(named(format!("Synkopa does not host `{f}` {}", if inst { "instruments" } else { "plugins" }))),
    }
}

/// Between messages: what the platform's UI loop needs to keep a plugin's own timers and
/// queued main-thread work going (JUCE posts to the main run loop on macOS).
fn idle() {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreFoundation", kind = "framework")]
        extern "C" {
            static kCFRunLoopDefaultMode: *const std::ffi::c_void;
            fn CFRunLoopRunInMode(mode: *const std::ffi::c_void, seconds: f64, return_after_source_handled: u8) -> i32;
        }
        // SAFETY: runs the calling (main) thread's own run loop once, without waiting
        unsafe {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.0, 0);
        }
    }
}

fn to_json<T: serde::Serialize>(v: T) -> Result<serde_json::Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

struct Vst3(wave_vst3::Vst3Handle);
struct Clap(wave_clap::ClapHandle);
struct Lv2(wave_lv2::Lv2Handle);

impl Control for Vst3 {
    fn state(&self) -> Result<Vec<u8>, String> {
        self.0.get_state().map_err(|e| e.to_string())
    }
    fn params(&self) -> Result<serde_json::Value, String> {
        to_json(self.0.params())
    }
    fn set_param(&self, id: u32, value: f64) -> Result<(), String> {
        self.0.set_param(id, value).map_err(|e| e.to_string())
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
    fn take_state_changed(&self) -> bool {
        self.0.take_state_changed()
    }
}

impl Control for Clap {
    fn state(&self) -> Result<Vec<u8>, String> {
        self.0.get_state().map_err(|e| e.to_string())
    }
    fn params(&self) -> Result<serde_json::Value, String> {
        to_json(self.0.params())
    }
    fn set_param(&self, id: u32, value: f64) -> Result<(), String> {
        self.0.set_param(id, value).map_err(|e| e.to_string())
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
    fn take_state_changed(&self) -> bool {
        self.0.take_state_changed()
    }
}

impl Control for Lv2 {
    fn state(&self) -> Result<Vec<u8>, String> {
        self.0.get_state()
    }
    fn params(&self) -> Result<serde_json::Value, String> {
        to_json(self.0.params())
    }
    fn set_param(&self, id: u32, value: f64) -> Result<(), String> {
        self.0.set_param(id, value)
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
    fn take_state_changed(&self) -> bool {
        self.0.take_state_changed()
    }
}
