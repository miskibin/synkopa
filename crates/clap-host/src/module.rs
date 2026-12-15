//! Loading a `.clap` module across Linux, macOS and Windows.
//!
//! - Linux: `.clap` is a shared object (`dlopen` + `dlsym("clap_entry")`).
//! - macOS: `.clap` is a bundle directory (`Contents/MacOS/<binary>`, loaded via
//!   `CFBundle` so the plugin finds its bundle resources), with a flat-file `dlopen`
//!   fallback for single-file test libraries.
//! - Windows: `.clap` is a DLL (`LoadLibraryW` + `GetProcAddress("clap_entry")`).
//!
//! Loaded modules stay resident for the lifetime of the process (same policy as
//! `wave-vst3` and `wave-lv2`: plugins frequently leave background threads or
//! static destructors behind that crash if the library is unmapped).

use std::collections::HashMap;
use std::ffi::{c_char, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;

use crate::error::ClapError;
use crate::sys::{
    clap_host, clap_plugin, clap_plugin_descriptor, clap_plugin_entry, clap_plugin_factory, clap_version_is_compatible,
    CLAP_PLUGIN_FACTORY_ID,
};

/// Whether `path` ends with `.clap` (case-insensitive).
pub(crate) fn has_clap_extension(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("clap"))
}

/// Convert a nullable C string to an owned UTF-8 `String`.
pub(crate) unsafe fn cstr_to_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: caller guarantees valid NUL-terminated C string when non-null.
    unsafe { CStr::from_ptr(ptr) }.to_string_lossy().trim().to_owned()
}

/// Read the NULL-terminated `features` string array from a descriptor.
pub(crate) unsafe fn read_features(features: *const *const c_char) -> Vec<String> {
    if features.is_null() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < 64 {
        // SAFETY: NULL-terminated pointer array per CLAP spec.
        let p = unsafe { *features.add(i) };
        if p.is_null() {
            break;
        }
        let s = unsafe { cstr_to_string(p) };
        if !s.is_empty() {
            out.push(s);
        }
        i += 1;
    }
    out
}

/// The binary file inside a `.clap` path whose size + mtime fingerprint detects
/// updates without loading vendor code.
pub fn resolve_binary(path: &Path) -> Result<PathBuf, ClapError> {
    #[cfg(target_os = "macos")]
    {
        if path.is_dir() {
            return mac::resolve_binary(path);
        }
    }
    if path.is_file() {
        return Ok(path.to_owned());
    }
    Err(ClapError::NoBinary { path: path.to_owned(), looked_in: path.display().to_string() })
}

/// A descriptor copied out of a CLAP factory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DescriptorInfo {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
    pub features: Vec<String>,
}

/// A loaded and initialised CLAP module.
pub(crate) struct Module {
    path: PathBuf,
    _lib: platform::Library,
    entry: *const clap_plugin_entry,
    factory: *const clap_plugin_factory,
}

// SAFETY: entry/factory pointers live for the lifetime of the resident module;
// plugin creation happens on the main thread.
unsafe impl Send for Module {}
unsafe impl Sync for Module {}

impl Module {
    /// Load (or return cached) CLAP module at `path`.
    pub(crate) fn load(path: &Path) -> Result<Arc<Self>, ClapError> {
        static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<Module>>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let key = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if let Some(existing) = cache.lock().get(&key).cloned() {
            return Ok(existing);
        }
        let loaded = Arc::new(Self::load_fresh(path)?);
        let mut guard = cache.lock();
        Ok(Arc::clone(guard.entry(key).or_insert(loaded)))
    }

    fn load_fresh(path: &Path) -> Result<Self, ClapError> {
        let lib = platform::Library::load(path)?;
        // SAFETY: `clap_entry` is the standard exported symbol of a CLAP module.
        let entry = unsafe { lib.clap_entry() }.ok_or_else(|| ClapError::MissingEntry { path: path.to_owned() })?;
        // SAFETY: entry is non-null and points to a static `clap_plugin_entry`.
        let entry_ref = unsafe { &*entry };
        if !clap_version_is_compatible(entry_ref.clap_version) {
            return Err(ClapError::Load {
                path: path.to_owned(),
                message: format!(
                    "incompatible CLAP version {}.{}.{}",
                    entry_ref.clap_version.major, entry_ref.clap_version.minor, entry_ref.clap_version.revision
                ),
            });
        }
        let path_str = path.to_string_lossy();
        let c_path = CString::new(path_str.as_bytes())
            .map_err(|_| ClapError::Load { path: path.to_owned(), message: "module path contains NUL byte".into() })?;
        if let Some(init) = entry_ref.init {
            // SAFETY: c_path is a valid NUL-terminated path string.
            let ok = unsafe { init(c_path.as_ptr()) };
            if !ok {
                return Err(ClapError::Load { path: path.to_owned(), message: "clap_entry.init returned false".into() });
            }
        }
        let get_factory = entry_ref.get_factory.ok_or_else(|| ClapError::NoFactory { path: path.to_owned() })?;
        // SAFETY: CLAP_PLUGIN_FACTORY_ID is NUL-terminated.
        let raw_factory = unsafe { get_factory(CLAP_PLUGIN_FACTORY_ID.as_ptr().cast()) };
        if raw_factory.is_null() {
            return Err(ClapError::NoFactory { path: path.to_owned() });
        }
        Ok(Self { path: path.to_owned(), _lib: lib, entry, factory: raw_factory.cast::<clap_plugin_factory>() })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// List all plugin descriptors exported by this module's factory.
    pub(crate) fn descriptors(&self) -> Result<Vec<DescriptorInfo>, ClapError> {
        // SAFETY: factory is non-null and valid for the lifetime of the resident module.
        let factory = unsafe { &*self.factory };
        let count_fn = factory.get_plugin_count.ok_or_else(|| ClapError::NoFactory { path: self.path.clone() })?;
        let get_fn = factory.get_plugin_descriptor.ok_or_else(|| ClapError::NoFactory { path: self.path.clone() })?;
        let count = unsafe { count_fn(self.factory) };
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            let desc: *const clap_plugin_descriptor = unsafe { get_fn(self.factory, i) };
            if desc.is_null() {
                continue;
            }
            let d = unsafe { &*desc };
            if !clap_version_is_compatible(d.clap_version) {
                continue;
            }
            let id = unsafe { cstr_to_string(d.id) };
            if id.is_empty() {
                continue;
            }
            let name = {
                let n = unsafe { cstr_to_string(d.name) };
                if n.is_empty() {
                    id.clone()
                } else {
                    n
                }
            };
            let vendor = unsafe { cstr_to_string(d.vendor) };
            let version = unsafe { cstr_to_string(d.version) };
            let features = unsafe { read_features(d.features) };
            out.push(DescriptorInfo { id, name, vendor, version, features });
        }
        Ok(out)
    }

    /// Instantiate a plugin by `plugin_id` on the main thread.
    pub(crate) unsafe fn create_plugin(&self, host: *const clap_host, plugin_id: &str) -> Result<*const clap_plugin, ClapError> {
        let _ = self.entry;
        let factory = unsafe { &*self.factory };
        let create_fn = factory.create_plugin.ok_or_else(|| ClapError::NoFactory { path: self.path.clone() })?;
        let c_id = CString::new(plugin_id).map_err(|_| ClapError::PluginNotFound { path: self.path.clone(), id: plugin_id.to_owned() })?;
        let plugin = unsafe { create_fn(self.factory, host, c_id.as_ptr()) };
        if plugin.is_null() {
            return Err(ClapError::PluginNotFound { path: self.path.clone(), id: plugin_id.to_owned() });
        }
        Ok(plugin)
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::ffi::{c_void, CStr, CString};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    use crate::error::ClapError;
    use crate::sys::clap_plugin_entry;

    pub(super) struct Library(*mut c_void);

    impl Library {
        pub(super) fn load(path: &Path) -> Result<Self, ClapError> {
            let c_path = CString::new(path.as_os_str().as_bytes())
                .map_err(|_| ClapError::Load { path: path.to_owned(), message: "path contains NUL".into() })?;
            // SAFETY: valid NUL-terminated path; RTLD_LOCAL keeps plugin symbols private.
            let handle = unsafe { libc::dlopen(c_path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
            if handle.is_null() {
                let err = unsafe { libc::dlerror() };
                let message =
                    if err.is_null() { "dlopen failed".into() } else { unsafe { CStr::from_ptr(err) }.to_string_lossy().into_owned() };
                return Err(ClapError::Load { path: path.to_owned(), message });
            }
            Ok(Self(handle))
        }

        pub(super) unsafe fn clap_entry(&self) -> Option<*const clap_plugin_entry> {
            let sym = unsafe { libc::dlsym(self.0, c"clap_entry".as_ptr()) };
            (!sym.is_null()).then_some(sym.cast::<clap_plugin_entry>())
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::path::{Path, PathBuf};

    use core_foundation::bundle::CFBundle;
    use core_foundation::url::CFURL;

    use crate::error::ClapError;

    pub(super) fn bundle(path: &Path) -> Result<CFBundle, ClapError> {
        CFURL::from_path(path, true)
            .and_then(CFBundle::new)
            .ok_or_else(|| ClapError::Load { path: path.to_owned(), message: "expected a macOS CLAP bundle directory".into() })
    }

    pub(super) fn resolve_binary(path: &Path) -> Result<PathBuf, ClapError> {
        bundle(path)?
            .executable_url()
            .and_then(|url| url.to_path())
            .filter(|p| p.is_file())
            .ok_or_else(|| ClapError::NoBinary { path: path.to_owned(), looked_in: "Contents/MacOS".into() })
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::{c_void, CStr, CString};
    use std::mem::ManuallyDrop;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    use core_foundation::base::TCFType;
    use core_foundation::bundle::{CFBundle, CFBundleLoadExecutableAndReturnError, CFBundleRef};
    use core_foundation::error::CFError;
    use core_foundation::string::{CFString, CFStringRef};

    use crate::error::ClapError;
    use crate::sys::clap_plugin_entry;

    extern "C" {
        fn CFBundleGetDataPointerForName(bundle: CFBundleRef, symbol_name: CFStringRef) -> *mut c_void;
    }

    pub(super) enum Library {
        Bundle(ManuallyDrop<CFBundle>),
        Dylib(*mut c_void),
    }

    impl Library {
        pub(super) fn load(path: &Path) -> Result<Self, ClapError> {
            if path.is_dir() {
                let bundle = super::mac::bundle(path)?;
                let mut error = std::ptr::null_mut();
                if unsafe { CFBundleLoadExecutableAndReturnError(bundle.as_concrete_TypeRef(), &mut error) } == 0 {
                    let message = if error.is_null() {
                        "Core Foundation could not load the bundle executable".into()
                    } else {
                        unsafe { CFError::wrap_under_create_rule(error) }.to_string()
                    };
                    return Err(ClapError::Load { path: path.to_owned(), message });
                }
                return Ok(Self::Bundle(ManuallyDrop::new(bundle)));
            }
            let c_path = CString::new(path.as_os_str().as_bytes())
                .map_err(|_| ClapError::Load { path: path.to_owned(), message: "path contains NUL".into() })?;
            let handle = unsafe { libc::dlopen(c_path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
            if handle.is_null() {
                let err = unsafe { libc::dlerror() };
                let message =
                    if err.is_null() { "dlopen failed".into() } else { unsafe { CStr::from_ptr(err) }.to_string_lossy().into_owned() };
                return Err(ClapError::Load { path: path.to_owned(), message });
            }
            Ok(Self::Dylib(handle))
        }

        pub(super) unsafe fn clap_entry(&self) -> Option<*const clap_plugin_entry> {
            let ptr = match self {
                Self::Bundle(b) => {
                    let name = CFString::new("clap_entry");
                    unsafe { CFBundleGetDataPointerForName(b.as_concrete_TypeRef(), name.as_concrete_TypeRef()) }
                }
                Self::Dylib(h) => unsafe { libc::dlsym(*h, c"clap_entry".as_ptr()) },
            };
            (!ptr.is_null()).then_some(ptr.cast::<clap_plugin_entry>())
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    use crate::error::ClapError;
    use crate::sys::clap_plugin_entry;

    pub(super) struct Library(windows_sys::Win32::Foundation::HMODULE);

    impl Library {
        pub(super) fn load(path: &Path) -> Result<Self, ClapError> {
            let wide: Vec<u16> = OsStr::new(path).encode_wide().chain(std::iter::once(0)).collect();
            let handle = unsafe { LoadLibraryW(wide.as_ptr()) };
            if handle.is_null() {
                return Err(ClapError::Load { path: path.to_owned(), message: std::io::Error::last_os_error().to_string() });
            }
            Ok(Self(handle))
        }

        pub(super) unsafe fn clap_entry(&self) -> Option<*const clap_plugin_entry> {
            let sym = unsafe { GetProcAddress(self.0, c"clap_entry".as_ptr().cast()) }?;
            Some(sym as *const clap_plugin_entry)
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    use std::path::Path;

    use crate::error::ClapError;
    use crate::sys::clap_plugin_entry;

    pub(super) struct Library;

    impl Library {
        pub(super) fn load(path: &Path) -> Result<Self, ClapError> {
            Err(ClapError::Load { path: path.to_owned(), message: "CLAP hosting is not supported on this platform".into() })
        }

        pub(super) unsafe fn clap_entry(&self) -> Option<*const clap_plugin_entry> {
            None
        }
    }
}
