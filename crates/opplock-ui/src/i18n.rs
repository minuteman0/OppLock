//! Internationalization strings (`EN` and `PT-BR`) for `opplock-ui`.

/// Supported desktop UI languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Language {
    #[default]
    En,
    PtBr,
}

impl Language {
    /// Parses a persisted language code (`"en"`, `"pt"`, `"pt-BR"`, etc.).
    pub fn from_code(code: &str) -> Self {
        let lower = code.trim().to_ascii_lowercase();
        if lower.starts_with("pt") {
            Self::PtBr
        } else {
            Self::En
        }
    }

    /// Canonical persisted code stored in `AppConfig.language`.
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::PtBr => "pt-BR",
        }
    }

    /// Display label shown in Settings.
    pub const fn label(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::PtBr => "Português (BR)",
        }
    }
}

/// All static UI copy and Virtual FFB tooltips (zero runtime allocations).
pub struct Strings {
    // Tabs & Header
    pub tab_drive: &'static str,
    pub tab_settings: &'static str,
    pub tab_diagnostics: &'static str,
    pub ffb_active: &'static str,
    pub ffb_bypass: &'static str,
    pub status_waiting_game: &'static str,
    pub status_udp_live: &'static str,
    pub status_udp_menu: &'static str,
    pub status_udp_idle: &'static str,
    pub status_pad_none: &'static str,
    pub status_hidhide_cloaked: &'static str,
    pub status_hidhide_off: &'static str,
    pub status_hidhide_missing: &'static str,

    // Late Cloaking Banner
    pub banner_late_cloak_title: &'static str,
    pub banner_late_cloak_desc: &'static str,
    pub btn_heal_usb_now: &'static str,
    pub btn_elevate_heal_usb: &'static str,
    pub btn_relaunch_admin: &'static str,
    pub healing_usb: &'static str,

    // Wheel Visualizer
    pub sec_virtual_wheel: &'static str,
    pub lbl_raw_stick: &'static str,
    pub lbl_virtual_wheel: &'static str,
    pub lbl_caster_torque: &'static str,
    pub lbl_yaw_torque: &'static str,
    pub lbl_driver_torque: &'static str,
    pub gate_menu_neutral: &'static str,
    pub gate_bypass: &'static str,
    pub gate_low_speed: &'static str,
    pub gate_active: &'static str,

    // Telemetry Tiles
    pub tile_drift_angle: &'static str,
    pub tile_peak: &'static str,
    pub tile_transitions: &'static str,
    pub tile_speed_rpm: &'static str,
    pub tile_odometer: &'static str,
    pub tile_run: &'static str,
    pub tile_no_car: &'static str,
    pub tile_waiting_udp_hint: &'static str,

    // Presets & Primary Sliders
    pub sec_ffb_tuning: &'static str,
    pub lbl_presets: &'static str,
    pub btn_save_preset: &'static str,
    pub btn_reset: &'static str,
    pub lbl_drivetrain_overrides: &'static str,
    pub scope_global: &'static str,
    pub override_active_hint: &'static str,

    pub lbl_self_align: &'static str,
    pub tip_self_align: &'static str,
    pub lbl_yaw_damping: &'static str,
    pub tip_yaw_damping: &'static str,
    pub lbl_wheel_weight: &'static str,
    pub tip_wheel_weight: &'static str,
    pub lbl_driver_grip: &'static str,
    pub tip_driver_grip: &'static str,
    pub lbl_min_speed: &'static str,
    pub tip_min_speed: &'static str,

    // Settings Sections
    pub sec_realtime_loop: &'static str,
    pub lbl_control_hz: &'static str,
    pub lbl_pacing_mode: &'static str,
    pub tip_pacing_eco: &'static str,
    pub tip_pacing_balanced: &'static str,
    pub tip_pacing_ultra: &'static str,

    pub sec_telemetry_udp: &'static str,
    pub lbl_udp_port: &'static str,
    pub btn_apply: &'static str,
    pub hint_forza_udp: &'static str,

    pub sec_controller_rumble: &'static str,
    pub lbl_rumble_passthrough: &'static str,
    pub lbl_rumble_strength: &'static str,
    pub tip_rumble_strength: &'static str,
    pub lbl_trigger_haptics: &'static str,
    pub tip_trigger_haptics: &'static str,
    pub lbl_trigger_haptics_strength: &'static str,
    pub tip_trigger_haptics_strength: &'static str,
    pub lbl_haptic_backend: &'static str,
    pub lbl_auto_hide: &'static str,
    pub tip_auto_hide: &'static str,
    pub lbl_input_backend: &'static str,
    pub lbl_shared_policy: &'static str,
    pub lbl_passthrough_buttons: &'static str,

    pub sec_advanced_ffb: &'static str,
    pub lbl_lead_time: &'static str,
    pub tip_lead_time: &'static str,
    pub lbl_brake_release: &'static str,
    pub tip_brake_release: &'static str,
    pub lbl_steer_expo: &'static str,
    pub tip_steer_expo: &'static str,
    pub lbl_speed_sens: &'static str,
    pub tip_speed_sens: &'static str,
    pub lbl_game_dz: &'static str,
    pub tip_game_dz: &'static str,
    pub hint_game_dz: &'static str,

    pub sec_hidhide_allowlist: &'static str,
    pub hint_hidhide_allowlist: &'static str,
    pub btn_add: &'static str,
    pub btn_remove: &'static str,

    pub sec_appearance: &'static str,
    pub lbl_theme: &'static str,
    pub theme_dark: &'static str,
    pub theme_light: &'static str,
    pub lbl_ui_scale: &'static str,
    pub lbl_language: &'static str,

    pub sec_maintenance: &'static str,
    pub lbl_debug_csv: &'static str,
    pub btn_reset_ffb: &'static str,
    pub btn_reset_odo: &'static str,
    pub btn_save_now: &'static str,
    pub btn_restore_defaults: &'static str,
    pub lbl_privilege: &'static str,
    pub priv_standard: &'static str,
    pub priv_admin: &'static str,

    // Diagnostics & Drivers
    pub sec_rt_performance: &'static str,
    pub sec_physics_inspector: &'static str,
    pub sec_hardware_drivers: &'static str,
    pub btn_reset_hist: &'static str,
    pub btn_recheck_drivers: &'static str,
    pub probing_drivers: &'static str,
    pub driver_installed: &'static str,
    pub driver_missing: &'static str,
}

const EN: Strings = Strings {
    tab_drive: "Drive",
    tab_settings: "Settings",
    tab_diagnostics: "Diagnostics",
    ffb_active: "FFB ON",
    ffb_bypass: "BYPASS",
    status_waiting_game: "Waiting for Forza",
    status_udp_live: "UDP Live",
    status_udp_menu: "In Menu",
    status_udp_idle: "No Telemetry",
    status_pad_none: "No Pad",
    status_hidhide_cloaked: "HidHide Cloaked",
    status_hidhide_off: "HidHide Off",
    status_hidhide_missing: "HidHide N/A",

    banner_late_cloak_title: "Forza opened before pad cloaking",
    banner_late_cloak_desc: "Forza may still hold an open handle to your physical controller. Cycle USB once or restart Forza to eliminate duplicate input.",
    btn_heal_usb_now: "Heal USB Now",
    btn_elevate_heal_usb: "Elevate & Heal USB",
    btn_relaunch_admin: "Relaunch as Admin",
    healing_usb: "Cycling USB ports...",

    sec_virtual_wheel: "Virtual FFB Wheel",
    lbl_raw_stick: "Raw Stick",
    lbl_virtual_wheel: "Virtual Wheel",
    lbl_caster_torque: "Caster",
    lbl_yaw_torque: "Yaw Gyro",
    lbl_driver_torque: "Driver",
    gate_menu_neutral: "MENU NEUTRAL",
    gate_bypass: "BYPASS",
    gate_low_speed: "LOW SPEED",
    gate_active: "ACTIVE",

    tile_drift_angle: "Drift Angle",
    tile_peak: "Peak",
    tile_transitions: "Trans",
    tile_speed_rpm: "Speed & RPM",
    tile_odometer: "Drift Odometer",
    tile_run: "Run",
    tile_no_car: "No active vehicle",
    tile_waiting_udp_hint: "Enable Data Out (Dash) in Forza HUD & Gameplay settings",

    sec_ffb_tuning: "Virtual FFB Tuning",
    lbl_presets: "Presets",
    btn_save_preset: "+ Save",
    btn_reset: "Reset",
    lbl_drivetrain_overrides: "Per-Drivetrain",
    scope_global: "Global",
    override_active_hint: "Custom override enabled for this drivetrain",

    lbl_self_align: "Self-Align",
    tip_self_align: "How strongly the virtual front wheels align with the road velocity vector during a slide (automatically softens during heavy front-axle understeer).",
    lbl_yaw_damping: "Yaw Stability",
    tip_yaw_damping: "Gyroscopic stabilization opposing rapid rear-end rotation (yaw rate). Calms whip-back transitions and prevents spinouts.",
    lbl_wheel_weight: "Rack Feel",
    tip_wheel_weight: "EPS steering-rack weight and hydraulic unwind damping during a drift. Straight-line driving stays crisp and 1:1 regardless of weight.",
    lbl_driver_grip: "Driver Authority",
    tip_driver_grip: "Biomechanical hand stiffness when actively steering against countersteer. Higher values let you initiate and deepen drifts with lighter thumb input.",
    lbl_min_speed: "Min Speed",
    tip_min_speed: "Speed threshold below which FFB torques fade smoothly to zero, keeping parking and low-speed maneuvers 100% direct.",

    sec_realtime_loop: "Real-Time Control Loop",
    lbl_control_hz: "Control Rate",
    lbl_pacing_mode: "Timer Precision",
    tip_pacing_eco: "Eco (0 us spin): Kernel high-res timer only — minimal CPU usage, ~200-600 us jitter.",
    tip_pacing_balanced: "Balanced (150 us spin): Low CPU footprint with sub-200 us tail jitter.",
    tip_pacing_ultra: "Ultra (500 us spin): Competition-grade pacing with sub-100 us p99.9 jitter.",

    sec_telemetry_udp: "Forza Telemetry (UDP Data Out)",
    lbl_udp_port: "Listen Port",
    btn_apply: "Apply",
    hint_forza_udp: "Forza -> Settings -> HUD & Gameplay -> Data Out: ON | IP: 127.0.0.1 | Dash format",

    sec_controller_rumble: "Controller, Cloaking & Rumble",
    lbl_rumble_passthrough: "Rumble Passthrough",
    lbl_rumble_strength: "Rumble Strength",
    tip_rumble_strength: "Scales Forza force-feedback motor vibration passed from the virtual pad back to your physical controller (rate-shaped <= 25 Hz with instant silence).",
    lbl_trigger_haptics: "Trigger Haptics (Impulse / Adaptive)",
    tip_trigger_haptics: "Synthesizes LT/L2 brake-lockup and RT/R2 wheelspin feedback from Forza's 60 Hz per-wheel UDP telemetry on Xbox One/Series (WGI Impulse Triggers) and Sony DualSense (Adaptive Triggers).",
    lbl_trigger_haptics_strength: "Trigger Strength",
    tip_trigger_haptics_strength: "Scales telemetry-driven brake-lockup (LT/L2) and wheelspin (RT/R2) trigger haptic intensity (rate-shaped <= 25 Hz with fast-edge onset).",
    lbl_haptic_backend: "Haptic Backend",
    lbl_auto_hide: "Auto-Hide Physical Pad (HidHide)",
    tip_auto_hide: "Automatically hides your physical controller from Forza via direct HidHide IOCTLs so the game only sees OppLock's virtual wheel.",
    lbl_input_backend: "Input Backend",
    lbl_shared_policy: "Uncloaked Policy",
    lbl_passthrough_buttons: "Uncloaked Buttons",

    sec_advanced_ffb: "Advanced FFB Dynamics",
    lbl_lead_time: "UDP Lead Time",
    tip_lead_time: "Predicts sideslip forward using d(beta)/dt to compensate for Forza's 60 Hz UDP transport latency.",
    lbl_brake_release: "Brake Release",
    tip_brake_release: "Reduces self-aligning caster pull under heavy braking so trail-braking and left-foot adjustments stay crisp.",
    lbl_steer_expo: "Drift Stick Expo",
    tip_steer_expo: "Progressive stick curve applied smoothly only during a slide (straight-line stays 1:1 linear). Higher values calm small mid-drift corrections.",
    lbl_speed_sens: "Speed Sensitivity",
    tip_speed_sens: "Optional straight-line steering attenuation at high speed (0% = 1:1 direct). Releases full authority automatically during a slide.",
    lbl_game_dz: "Game Deadzone",
    tip_game_dz: "Matches Forza's Steering Axis Deadzone Inside (24% by default in Forza) so small countersteer angles are not swallowed by the game.",
    hint_game_dz: "Forza default is 24% — set to 0% if you lowered Steering Deadzone Inside to 0 in Forza.",

    sec_hidhide_allowlist: "HidHide Application Allowlist",
    hint_hidhide_allowlist: "Optional .exe paths allowed to see your physical controller while cloaked.",
    btn_add: "Add",
    btn_remove: "Remove",

    sec_appearance: "Appearance & Language",
    lbl_theme: "Theme",
    theme_dark: "Dark",
    theme_light: "Light",
    lbl_ui_scale: "UI Scale",
    lbl_language: "Language",

    sec_maintenance: "Diagnostics, Privileges & Maintenance",
    lbl_debug_csv: "Record Per-Tick CSV Trace",
    btn_reset_ffb: "Reset FFB State",
    btn_reset_odo: "Reset Odometer",
    btn_save_now: "Save Settings",
    btn_restore_defaults: "Restore Defaults",
    lbl_privilege: "Privilege Level",
    priv_standard: "Standard User (asInvoker)",
    priv_admin: "Administrator (Elevated)",

    sec_rt_performance: "Real-Time Loop Performance",
    sec_physics_inspector: "Live Virtual FFB Physics",
    sec_hardware_drivers: "Hardware, Privileges & Kernel Drivers",
    btn_reset_hist: "Reset Histograms",
    btn_recheck_drivers: "Re-check Drivers",
    probing_drivers: "Probing Windows drivers...",
    driver_installed: "Installed",
    driver_missing: "Not Detected",
};

const PT_BR: Strings = Strings {
    tab_drive: "Pilotar",
    tab_settings: "Ajustes",
    tab_diagnostics: "Diagnóstico",
    ffb_active: "FFB ATIVO",
    ffb_bypass: "BYPASS",
    status_waiting_game: "Aguardando Forza",
    status_udp_live: "UDP Ativo",
    status_udp_menu: "No Menu",
    status_udp_idle: "Sem Telemetria",
    status_pad_none: "Sem Controle",
    status_hidhide_cloaked: "HidHide Oculto",
    status_hidhide_off: "HidHide Off",
    status_hidhide_missing: "HidHide N/D",

    banner_late_cloak_title: "Forza abriu antes do ocultamento do controle",
    banner_late_cloak_desc: "O Forza pode ainda manter o controle físico aberto. Ciclar USB ou reiniciar o Forza elimina entrada duplicada.",
    btn_heal_usb_now: "Ciclar USB Agora",
    btn_elevate_heal_usb: "Elevar e Ciclar USB",
    btn_relaunch_admin: "Reabrir como Admin",
    healing_usb: "Ciclando portas USB...",

    sec_virtual_wheel: "Volante FFB Virtual",
    lbl_raw_stick: "Analógico",
    lbl_virtual_wheel: "Volante Virtual",
    lbl_caster_torque: "Caster",
    lbl_yaw_torque: "Giroscópio Yaw",
    lbl_driver_torque: "Piloto",
    gate_menu_neutral: "MENU NEUTRO",
    gate_bypass: "BYPASS",
    gate_low_speed: "VEL. BAIXA",
    gate_active: "ATIVO",

    tile_drift_angle: "Ângulo de Drift",
    tile_peak: "Pico",
    tile_transitions: "Trans",
    tile_speed_rpm: "Velocidade & RPM",
    tile_odometer: "Odômetro de Drift",
    tile_run: "Atual",
    tile_no_car: "Nenhum veículo ativo",
    tile_waiting_udp_hint: "Ative Saída de Dados (Dash) em HUD e Jogabilidade no Forza",

    sec_ffb_tuning: "Ajuste do FFB Virtual",
    lbl_presets: "Perfis",
    btn_save_preset: "+ Salvar",
    btn_reset: "Resetar",
    lbl_drivetrain_overrides: "Por Tração",
    scope_global: "Global",
    override_active_hint: "Ajuste dedicado ativo para esta tração",

    lbl_self_align: "Contra-Esterço",
    tip_self_align: "Força com que as rodas dianteiras se alinham com a trajetória durante o drift (reduz automaticamente em substerço severo de frente).",
    lbl_yaw_damping: "Estabilidade (Yaw)",
    tip_yaw_damping: "Estabilização giroscópica contra rotações bruscas da traseira. Evita chicoteadas nas transições e rodadas.",
    lbl_wheel_weight: "Peso & Suavidade",
    tip_wheel_weight: "Peso da caixa EPS e amortecimento hidráulico durante o drift. Andar reto continua 1:1 e instantâneo.",
    lbl_driver_grip: "Autoridade Piloto",
    tip_driver_grip: "Firmeza das mãos ao esterçar contra o contra-esterço. Valores maiores facilitam iniciar e aprofundar o ângulo.",
    lbl_min_speed: "Vel. Mínima",
    tip_min_speed: "Velocidade abaixo da qual os torques de FFB zeram suavemente, mantendo manobras lentas 100% diretas.",

    sec_realtime_loop: "Loop de Controle em Tempo Real",
    lbl_control_hz: "Taxa do Loop",
    lbl_pacing_mode: "Precisão do Timer",
    tip_pacing_eco: "Eco (0 us spin): Apenas timer de alta resolução do Windows — menor CPU, jitter ~200-600 us.",
    tip_pacing_balanced: "Balanced (150 us spin): Baixo uso de CPU com jitter abaixo de 200 us.",
    tip_pacing_ultra: "Ultra (500 us spin): Precisão competitiva com p99.9 abaixo de 100 us.",

    sec_telemetry_udp: "Telemetria Forza (UDP Data Out)",
    lbl_udp_port: "Porta UDP",
    btn_apply: "Aplicar",
    hint_forza_udp: "Forza -> Configurações -> HUD e Jogabilidade -> Data Out: LIGADO | IP: 127.0.0.1",

    sec_controller_rumble: "Controle, HidHide & Vibração",
    lbl_rumble_passthrough: "Repasse de Vibração (Rumble)",
    lbl_rumble_strength: "Força da Vibração",
    tip_rumble_strength: "Escala a vibração recebida do Forza no controle virtual de volta para seu controle físico (modelada <= 25 Hz com corte imediato).",
    lbl_trigger_haptics: "Háptico nos Gatilhos (Impulse / Adaptive)",
    tip_trigger_haptics: "Sintetiza bloqueio de freio no LT/L2 e patinagem no RT/R2 direto da telemetria UDP 60 Hz do Forza em controles Xbox One/Series (WGI) e Sony DualSense.",
    lbl_trigger_haptics_strength: "Força dos Gatilhos",
    tip_trigger_haptics_strength: "Escala a intensidade do feedback nos gatilhos (LT/L2 freio e RT/R2 aceleração), modelado <= 25 Hz com ataque rápido.",
    lbl_haptic_backend: "Backend Háptico",
    lbl_auto_hide: "Ocultar Controle Físico (HidHide)",
    tip_auto_hide: "Oculta automaticamente o controle físico do Forza via IOCTLs diretos do HidHide para evitar entrada dupla.",
    lbl_input_backend: "Leitura do Controle",
    lbl_shared_policy: "Política Sem Ocultar",
    lbl_passthrough_buttons: "Botões Repassados",

    sec_advanced_ffb: "Dinâmica Avançada do FFB",
    lbl_lead_time: "Antecipação UDP",
    tip_lead_time: "Prevê o ângulo de deriva via d(beta)/dt para compensar a latência do UDP 60 Hz do Forza.",
    lbl_brake_release: "Alívio na Frenagem",
    tip_brake_release: "Reduz a força de caster em frenagens fortes para manter o trail-braking preciso.",
    lbl_steer_expo: "Expo no Drift",
    tip_steer_expo: "Curva progressiva do analógico aplicada apenas durante o drift (em linha reta permanece 1:1 linear) para acalmar micro-correções.",
    lbl_speed_sens: "Sensib. Velocidade",
    tip_speed_sens: "Atenuação opcional da direção em retas de alta velocidade (0% = 1:1 direto). Libera controle total ao derrapar.",
    lbl_game_dz: "Zona Morta Jogo",
    tip_game_dz: "Casa com a Zona Morta Interna da Direção do Forza (24% por padrão) para o jogo não engolir o contra-esterço inicial.",
    hint_game_dz: "Padrão do Forza = 24% — coloque 0% se você zerou a Zona Morta Interna dentro do Forza.",

    sec_hidhide_allowlist: "Apps Permitidos no HidHide",
    hint_hidhide_allowlist: "Caminhos .exe opcionais que podem enxergar o controle físico enquanto oculto.",
    btn_add: "Adicionar",
    btn_remove: "Remover",

    sec_appearance: "Aparência & Idioma",
    lbl_theme: "Tema",
    theme_dark: "Escuro",
    theme_light: "Claro",
    lbl_ui_scale: "Escala UI",
    lbl_language: "Idioma",

    sec_maintenance: "Diagnóstico, Privilégios & Manutenção",
    lbl_debug_csv: "Gravar Trace CSV por Tick",
    btn_reset_ffb: "Resetar Estado FFB",
    btn_reset_odo: "Zerar Odômetro",
    btn_save_now: "Salvar Agora",
    btn_restore_defaults: "Restaurar Padrões",
    lbl_privilege: "Privilégio Atual",
    priv_standard: "Usuário Padrão (asInvoker)",
    priv_admin: "Administrador (Elevado)",

    sec_rt_performance: "Desempenho do Loop em Tempo Real",
    sec_physics_inspector: "Física do Volante FFB ao Vivo",
    sec_hardware_drivers: "Hardware, Privilégios & Drivers",
    btn_reset_hist: "Zerar Histogramas",
    btn_recheck_drivers: "Reverificar Drivers",
    probing_drivers: "Verificando drivers no Windows...",
    driver_installed: "Instalado",
    driver_missing: "Não Detectado",
};

/// Returns the static localized string table for `lang`.
pub const fn strings_for(lang: Language) -> &'static Strings {
    match lang {
        Language::En => &EN,
        Language::PtBr => &PT_BR,
    }
}
