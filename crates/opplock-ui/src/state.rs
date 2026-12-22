//! Estado frio da interface minimalista, validação da porta UDP, parser de CLI
//! e agendamento adaptativo de repaint para `opplock-ui`.

use std::path::Path;
use std::time::{Duration, Instant};

use opplock_core::constants::{MAX_UDP_PORT, MIN_UDP_PORT};
use opplock_core::{ActiveConfig, AppConfig, PacingMode, PresetConfig, snap_control_hz};
use opplock_engine::UiSnapshot;

use crate::i18n::{Strings, strings};

/// Intervalo de repaint ativo (~60 Hz) quando há telemetria, interação ou janela aberta.
pub const REPAINT_ACTIVE: Duration = Duration::from_millis(16);
/// Intervalo de repaint ocioso (10 Hz) quando nada está acontecendo.
pub const REPAINT_IDLE: Duration = Duration::from_millis(100);
/// Debounce antes de persistir sliders contínuos em `settings.json`.
pub const COLD_SAVE_DEBOUNCE: Duration = Duration::from_millis(320);
/// Janela em que a interface continua a 60 Hz após qualquer interação.
pub const INTERACTION_ACTIVE_WINDOW: Duration = Duration::from_millis(750);
/// Duração padrão de um aviso transitório (toast).
pub const TOAST_DURATION: Duration = Duration::from_secs(4);

/// Janela sobreposta aberta pelo menu de engrenagem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Overlay {
    Settings,
    About,
}

/// Seção selecionada na janela de Configurações.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SettingsSection {
    #[default]
    Telemetry,
    Vibration,
}

/// Estado do ponto de status no canto superior direito.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AssistStatus {
    /// Assistência desligada (toggle geral desligado) — vermelho.
    Off,
    /// Assistência ligada, mas sem telemetria do jogo — amarelo.
    Waiting,
    /// Assistência ligada e recebendo telemetria do jogo — verde.
    Connected,
}

impl AssistStatus {
    /// Deriva o status a partir do toggle geral e do recebimento de telemetria.
    pub const fn from_state(enabled: bool, telemetry_receiving: bool) -> Self {
        if !enabled {
            Self::Off
        } else if telemetry_receiving {
            Self::Connected
        } else {
            Self::Waiting
        }
    }

    /// Texto de tooltip em PT-BR.
    pub const fn tooltip(self) -> &'static str {
        let s = strings();
        match self {
            Self::Off => s.status_off,
            Self::Waiting => s.status_waiting,
            Self::Connected => s.status_connected,
        }
    }
}

/// Flags de linha de comando do `opplock.exe`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchFlags {
    pub dry_run: bool,
    pub synthetic: bool,
    pub hz: Option<u16>,
    pub pacing: Option<PacingMode>,
    pub port: Option<u16>,
    pub check_drivers: bool,
    pub heal_usb_only: bool,
    pub auto_heal: bool,
    pub help: bool,
}

/// Faz o parse dos argumentos de linha de comando (sem `argv[0]`) em [`LaunchFlags`].
pub fn parse_cli_args<I, S>(args: I) -> Result<LaunchFlags, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut flags = LaunchFlags::default();
    let mut iter = args.into_iter();

    while let Some(raw_arg) = iter.next() {
        let arg = raw_arg.as_ref();
        match arg {
            "-h" | "--help" => flags.help = true,
            "--dry-run" => flags.dry_run = true,
            "--synthetic" => flags.synthetic = true,
            "--check-drivers" => flags.check_drivers = true,
            "--heal-usb-only" => flags.heal_usb_only = true,
            "--auto-heal" => flags.auto_heal = true,
            "--hz" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--hz requer um valor (60|125|250|500)".to_string())?;
                let parsed = val
                    .as_ref()
                    .parse::<u16>()
                    .map_err(|_| format!("valor inválido para --hz `{}`", val.as_ref()))?;
                flags.hz = Some(snap_control_hz(parsed));
            }
            "--pacing" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--pacing requer um valor (eco|balanced|ultra)".to_string())?;
                flags.pacing = Some(match val.as_ref().to_ascii_lowercase().as_str() {
                    "eco" => PacingMode::Eco,
                    "balanced" => PacingMode::Balanced,
                    "ultra" => PacingMode::Ultra,
                    other => {
                        return Err(format!(
                            "valor inválido para --pacing `{other}` (esperado: eco | balanced | ultra)"
                        ));
                    }
                });
            }
            "--port" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--port requer um número de porta UDP".to_string())?;
                let port = val
                    .as_ref()
                    .parse::<u16>()
                    .map_err(|_| format!("valor inválido para --port `{}`", val.as_ref()))?;
                flags.port = Some(port.clamp(MIN_UDP_PORT, MAX_UDP_PORT));
            }
            unknown => return Err(format!("argumento desconhecido `{unknown}` (use --help)")),
        }
    }

    Ok(flags)
}

/// Aviso transitório exibido na parte inferior da janela.
#[derive(Debug, Clone)]
pub struct ToastNotice {
    pub message: String,
    pub is_error: bool,
    pub expires_at: Instant,
}

/// Ações emitidas pelos widgets durante um quadro, tratadas por `OppLockApp`.
#[derive(Debug, Default)]
pub struct UiActions {
    /// `ActiveConfig` mudou (publicar sem bloqueio no Control imediatamente).
    pub publish_hot: bool,
    /// `AppConfig` mudou e deve ser aplicado/persistido imediatamente (toggle/botão).
    pub apply_cold_now: bool,
    /// `AppConfig` mudou durante arraste contínuo (persistência com debounce).
    pub mark_cold_dirty: bool,
    /// Nova porta UDP validada para aplicar ao vivo.
    pub set_udp_port: Option<u16>,
    /// Qualquer interação do usuário neste quadro (mantém 60 Hz por um tempo).
    pub interacted: bool,
}

/// Estado frio da interface, de propriedade exclusiva da thread da UI.
#[derive(Debug)]
pub struct UiState {
    pub config: AppConfig,
    pub menu_open: bool,
    pub overlay: Option<Overlay>,
    pub settings_section: SettingsSection,
    pub udp_port_draft: String,
    pub toast: Option<ToastNotice>,
    pub config_dirty_since: Option<Instant>,
    pub last_interaction: Instant,
    pub dry_run: bool,
    pub synthetic: bool,
    pub handover_pending: bool,
}

impl UiState {
    /// Constrói o estado da UI a partir de um [`AppConfig`] sanitizado.
    pub fn new(mut config: AppConfig, dry_run: bool, synthetic: bool) -> Self {
        config.sanitize();
        let udp_port_draft = config.udp_port.to_string();
        Self {
            config,
            menu_open: false,
            overlay: None,
            settings_section: SettingsSection::Telemetry,
            udp_port_draft,
            toast: None,
            config_dirty_since: None,
            last_interaction: Instant::now(),
            dry_run,
            synthetic,
            handover_pending: false,
        }
    }

    /// Retorna a tabela de textos em PT-BR.
    pub fn strings(&self) -> &'static Strings {
        strings()
    }

    /// Compila o `ActiveConfig` quente correspondente à configuração atual e ao snapshot.
    pub fn compile_active_config(&self, snap: &UiSnapshot) -> ActiveConfig {
        self.config.to_active_config(snap.physical_pad_cloaked)
    }

    /// Deriva o status do ponto colorido (vermelho/amarelo/verde).
    pub fn status(&self, snap: &UiSnapshot) -> AssistStatus {
        AssistStatus::from_state(self.config.enabled, snap.telemetry_receiving)
    }

    /// Valida e aplica `udp_port_draft` em `config.udp_port`.
    pub fn apply_udp_port_draft(&mut self) -> Result<u16, String> {
        let trimmed = self.udp_port_draft.trim();
        let port = trimmed
            .parse::<u16>()
            .map_err(|_| format!("Porta inválida `{trimmed}`"))?;
        if !(MIN_UDP_PORT..=MAX_UDP_PORT).contains(&port) {
            return Err(format!(
                "A porta deve estar entre {MIN_UDP_PORT} e {MAX_UDP_PORT}"
            ));
        }
        self.config.udp_port = port;
        self.udp_port_draft = port.to_string();
        Ok(port)
    }

    /// Saves all main-screen settings to a preset JSON file.
    pub fn save_preset_to_path(&self, path: &Path) -> Result<(), String> {
        let payload = PresetConfig::from_config(&self.config);
        let json = payload
            .to_json_pretty()
            .map_err(|err| format!("Erro ao gerar preset: {err}"))?;
        std::fs::write(path, json).map_err(|err| format!("Erro ao salvar preset: {err}"))
    }

    /// Loads a preset JSON file and applies its main-screen settings to the current config.
    pub fn load_preset_from_path(&mut self, path: &Path) -> Result<(), String> {
        let raw =
            std::fs::read_to_string(path).map_err(|err| format!("Erro ao ler preset: {err}"))?;
        let preset = PresetConfig::from_json(&raw)
            .map_err(|err| format!("Arquivo de preset inválido: {err}"))?;
        preset.apply_to(&mut self.config);
        self.udp_port_draft = self.config.udp_port.to_string();
        Ok(())
    }

    /// Atualiza a geometria lembrada da janela. Retorna `true` quando mudou de forma relevante.
    pub fn update_window_geometry(
        &mut self,
        x: Option<f32>,
        y: Option<f32>,
        width: f32,
        height: f32,
    ) -> bool {
        if !width.is_finite() || !height.is_finite() || width < 320.0 || height < 360.0 {
            return false;
        }
        let mut next = self.config.window;
        if let Some(px) = x
            && px.is_finite()
        {
            next.x = Some(px.round());
        }
        if let Some(py) = y
            && py.is_finite()
        {
            next.y = Some(py.round());
        }
        next.width = width.round();
        next.height = height.round();
        next.sanitize();

        let changed = (next.width - self.config.window.width).abs() >= 2.0
            || (next.height - self.config.window.height).abs() >= 2.0
            || next.x != self.config.window.x
            || next.y != self.config.window.y;
        if changed {
            self.config.window = next;
        }
        changed
    }

    /// Exibe um aviso transitório por [`TOAST_DURATION`].
    pub fn set_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.toast = Some(ToastNotice {
            message: msg.into(),
            is_error,
            expires_at: Instant::now() + TOAST_DURATION,
        });
    }

    /// Remove avisos expirados.
    pub fn prune_toast(&mut self, now: Instant) {
        if self.toast.as_ref().is_some_and(|t| now >= t.expires_at) {
            self.toast = None;
        }
    }

    /// Marca a configuração fria como suja para persistência com debounce.
    pub fn mark_cold_dirty(&mut self, now: Instant) {
        if self.config_dirty_since.is_none() {
            self.config_dirty_since = Some(now);
        }
    }

    /// Retorna `true` quando a configuração fria pendente deve ser persistida.
    pub fn should_flush_cold_config(&self, now: Instant) -> bool {
        self.config_dirty_since
            .is_some_and(|since| now.saturating_duration_since(since) >= COLD_SAVE_DEBOUNCE)
    }

    /// Taxa adaptativa de repaint: 60 Hz quando ativo; 10 Hz quando ocioso.
    pub fn desired_repaint_interval(&self, snap: &UiSnapshot, now: Instant) -> Duration {
        let recent_interaction =
            now.saturating_duration_since(self.last_interaction) < INTERACTION_ACTIVE_WINDOW;
        let active_stream = snap.telemetry_receiving
            || snap.heal_in_progress
            || self.menu_open
            || self.overlay.is_some()
            || self.config_dirty_since.is_some()
            || recent_interaction;

        if active_stream {
            REPAINT_ACTIVE
        } else {
            REPAINT_IDLE
        }
    }
}
