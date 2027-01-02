//! OS integration: the single-instance guard, the agents' command shims,
//! the user's `gsd` command, the Dock/window icons, the installed code
//! editors and web browsers, the window's display server on Linux, pasting
//! what a page of the in-app browser copied there, the power state, whether a
//! terminal's shell is idle, the system's trash, video decoding for backdrops
//! and starting again without Windows' RedirectionGuard.

/// The app's name where the user or a model reads it. The binary, the data
/// folder and the system identifiers keep `gentle-shell-gpui`; "Gentle Shell"
/// alone is the CLI this app drives.
pub const APP_NAME: &str = "Dash Shell";

pub mod browsers;
#[cfg(any(target_os = "linux", test))]
pub mod desktop_entry;
pub mod display;
pub mod font_metadata;
pub mod gsd;
pub mod icons;
pub mod ides;
pub mod instance;
#[cfg(target_os = "linux")]
pub mod page_clipboard;
pub mod power;
pub mod redirection_guard;
pub mod shell_idle;
pub mod shims;
pub mod trash;
pub mod underlay;
pub mod video;
pub mod workflows;
