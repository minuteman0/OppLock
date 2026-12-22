#![forbid(unsafe_code)]
//! Interface desktop nativa em `egui` / `eframe` para o `OppLock` (`opplock-ui`).
//!
//! Todo o código inseguro, de hardware e de threads em tempo real fica atrás do `opplock-engine`.

pub mod app;
pub mod i18n;
pub mod state;
pub mod theme;
pub mod widgets;

pub use app::{OppLockApp, build_app_icon};
pub use i18n::{Strings, strings};
pub use opplock_core;
pub use opplock_engine;
pub use state::{
    AssistStatus, COLD_SAVE_DEBOUNCE, INTERACTION_ACTIVE_WINDOW, LaunchFlags, Overlay,
    REPAINT_ACTIVE, REPAINT_IDLE, SettingsSection, UiActions, UiState, parse_cli_args,
};
