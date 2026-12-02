//! A macOS plugin receives its CFBundleRef to locate presets and other resources.
use std::ffi::CStr;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};

use core_foundation::base::TCFType;
use core_foundation::bundle::{CFBundle, CFBundleLoadExecutableAndReturnError, CFBundleRef};
use core_foundation::error::CFError;
use core_foundation::string::CFString;
use core_foundation::url::CFURL;

use crate::Vst3Error;

fn bundle(path: &Path) -> Result<CFBundle, Vst3Error> {
    CFURL::from_path(path, true)
        .and_then(CFBundle::new)
        .ok_or_else(|| Vst3Error::Load { path: path.to_owned(), message: "expected a macOS VST3 bundle directory".into() })
}

/// Fingerprint the actual executable named in Info.plist without executing vendor code.
pub(crate) fn resolve_binary(path: &Path) -> Result<PathBuf, Vst3Error> {
    bundle(path)?
        .executable_url()
        .and_then(|url| url.to_path())
        .filter(|path| path.is_file())
        .ok_or_else(|| Vst3Error::NoBinary { path: path.to_owned(), looked_in: "Contents/MacOS".into() })
}

pub(super) struct LibraryHandle(ManuallyDrop<CFBundle>);

impl LibraryHandle {
    pub(super) fn load(path: &Path) -> Result<Self, Vst3Error> {
        let bundle = bundle(path)?;
        let mut error = std::ptr::null_mut();
        // SAFETY: the bundle and out pointer are live. CF returns an owned error on failure.
        if unsafe { CFBundleLoadExecutableAndReturnError(bundle.as_concrete_TypeRef(), &mut error) } == 0 {
            let message = if error.is_null() {
                "Core Foundation could not load the bundle executable".into()
            } else {
                unsafe { CFError::wrap_under_create_rule(error) }.to_string()
            };
            return Err(Vst3Error::Load { path: path.to_owned(), message });
        }
        // Like the other hosts, keep loaded vendor code resident through process exit.
        Ok(Self(ManuallyDrop::new(bundle)))
    }

    pub(super) unsafe fn enter(&self) -> bool {
        type Entry = unsafe extern "C" fn(CFBundleRef) -> bool;
        // The SDK spells this bundleEntry. Some Rust-made plugins export BundleEntry.
        self.symbol::<Entry>(b"bundleEntry\0")
            .or_else(|| self.symbol::<Entry>(b"BundleEntry\0"))
            .is_some_and(|entry| entry(self.0.as_concrete_TypeRef()))
    }

    /// The caller supplies the ABI and signature of the named VST3 export.
    pub(super) unsafe fn symbol<F: Copy>(&self, name: &[u8]) -> Option<F> {
        let name = CStr::from_bytes_with_nul(name).ok()?.to_str().ok()?;
        let ptr = self.0.function_pointer_for_name(CFString::new(name));
        debug_assert_eq!(std::mem::size_of::<F>(), std::mem::size_of_val(&ptr));
        (!ptr.is_null()).then(|| std::mem::transmute_copy(&ptr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_fingerprints_the_executable_named_by_the_bundle() {
        let root = crate::module::scratch_dir("mac-fingerprint");
        let contents = root.join("Renamed.vst3/Contents");
        std::fs::create_dir_all(contents.join("MacOS")).unwrap();
        let executable = contents.join("MacOS/WAVE Demo Synth");
        std::fs::write(&executable, b"fingerprint without loading code").unwrap();
        std::fs::write(contents.join("Info.plist"), include_bytes!("../../demo-synth/Info.plist")).unwrap();
        let resolved = resolve_binary(&root.join("Renamed.vst3")).unwrap();
        assert_eq!(resolved.canonicalize().unwrap(), executable.canonicalize().unwrap());
        std::fs::remove_dir_all(root).unwrap();
    }
}
