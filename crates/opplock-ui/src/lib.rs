#![forbid(unsafe_code)]
//! Native `egui` / `eframe` desktop GUI for `OppLock` (`opplock-ui`).
//!
//! Strictly `#![forbid(unsafe_code)]` — all hardware, kernel, and real-time threading
//! concerns live behind `opplock-engine`.

pub mod app;
pub mod i18n;
pub mod state;
pub mod theme;
pub mod widgets;

pub use app::{OppLockApp, build_app_icon};
pub use i18n::{Language, Strings, strings_for};
pub use opplock_core;
pub use opplock_engine;
pub use state::{
    AsyncDriverProbe, COLD_SAVE_DEBOUNCE, INTERACTION_ACTIVE_WINDOW, LaunchFlags, PrivilegeAction,
    REPAINT_ACTIVE, REPAINT_IDLE, TuningScope, UiActions, UiState, UiTab, format_distance,
    format_gear, format_latency_ns, parse_cli_args, primary_heal_action,
};
