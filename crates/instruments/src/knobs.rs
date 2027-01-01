//! An instrument's settings as one table for the project, the automation, MIDI and the panel.

#[derive(Clone, Copy, Debug)]
pub struct Knob {
    pub id: &'static str,
    pub min: f32,
    pub max: f32,
    pub def: f32,
    /// The knob's travel is logarithmic.
    pub log: bool,
    /// Automation and MIDI can move it while it plays (a room is computed, not turned).
    pub live: bool,
    pub integer: bool,
}

impl Knob {
    pub fn norm(&self, x: f32) -> f32 {
        let x = x.clamp(self.min, self.max);
        if self.log {
            (x / self.min).ln() / (self.max / self.min).ln()
        } else {
            (x - self.min) / (self.max - self.min)
        }
    }

    pub fn denorm(&self, v: f32) -> f32 {
        let v = v.clamp(0.0, 1.0);
        if self.log {
            self.min * (self.max / self.min).powf(v)
        } else {
            self.min + (self.max - self.min) * v
        }
    }
}

/// A factory preset: its name and what it changes against the defaults.
pub type Preset = (&'static str, &'static [(&'static str, f32)]);

/// `knobs! { /// docs  State "what errors call it"; id: min, max, default, logarithmic, live; … }`:
/// the state a project keeps, with [`Knob`]s to turn it.
#[doc(hidden)]
#[macro_export]
macro_rules! __knobs {
    ($(#[$top:meta])* $State:ident $name:literal; $($(#[$doc:meta])* $id:ident: $min:literal, $max:literal, $def:literal, $log:literal, $live:literal $(, $integer:literal)?;)*) => {
        $(#[$top])*
        #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        #[serde(default)]
        pub struct $State {
            /// Factory preset name (display only; `None` once edited).
            #[serde(skip_serializing_if = "Option::is_none")]
            pub preset: Option<String>,
            $($(#[$doc])* pub $id: f32,)*
        }

        impl Default for $State {
            fn default() -> Self {
                Self { preset: None, $($id: $def,)* }
            }
        }

        pub const KNOBS: &[$crate::knobs::Knob] =
            &[$($crate::knobs::Knob { id: stringify!($id), min: $min, max: $max, def: $def, log: $log, live: $live, integer: false $(|| $integer)? },)*];
        pub const N: usize = KNOBS.len();

        impl $State {
            pub fn values(&self) -> [f32; N] {
                [$(self.$id,)*]
            }

            pub fn get_mut(&mut self, id: &str) -> Option<&mut f32> {
                match id {
                    $(stringify!($id) => Some(&mut self.$id),)*
                    _ => None,
                }
            }

            /// Brings settings from a stored project into range; a missing number (NaN) takes the default.
            pub fn normalize(&mut self) {
                for k in KNOBS {
                    if let Some(v) = self.get_mut(k.id) {
                        *v = if v.is_finite() { if k.integer { v.round() } else { *v }.clamp(k.min, k.max) } else { k.def };
                    }
                }
            }

            pub fn check(&self) -> Result<(), String> {
                match KNOBS.iter().zip(self.values()).find(|(k, v)| !(v.is_finite() && (!k.integer || v.fract() == 0.0) && (k.min..=k.max).contains(v))) {
                    Some((k, _)) => Err(format!("{} {} must be {}..{}", $name, k.id, k.min, k.max)),
                    None => Ok(()),
                }
            }

            /// The state of factory preset `name` of `all`.
            fn from_preset(all: &[$crate::knobs::Preset], name: &str) -> Option<Self> {
                let (name, set) = all.iter().find(|(n, _)| n.eq_ignore_ascii_case(name))?;
                let mut s = Self { preset: Some((*name).to_owned()), ..Default::default() };
                for (id, x) in *set {
                    if let Some(v) = s.get_mut(id) {
                        *v = *x;
                    }
                }
                Some(s)
            }
        }
    };
}
pub use __knobs as knobs;
