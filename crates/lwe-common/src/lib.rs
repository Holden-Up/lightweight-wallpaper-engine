//! Code shared by the LWE engine (`lightweight-wallpaper`) and the settings app
//! (`lwe-settings`): the config schema and the pure math both sides must agree on.

pub mod clock;
pub mod config;
pub mod dsp;
pub mod geom;
pub mod images;
pub mod layout;
pub mod lua;
pub mod media;
pub mod pause;
pub mod script;
#[cfg(windows)]
pub mod sys;
#[cfg(windows)]
pub mod shell;
