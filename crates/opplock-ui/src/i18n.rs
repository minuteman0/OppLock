//! Textos da interface em português (PT-BR) para o `OppLock` minimalista.

/// Textos estáticos exibidos na interface.
pub struct Strings {
    pub app_name: &'static str,
    pub menu_settings: &'static str,
    pub menu_about: &'static str,

    pub assist_toggle: &'static str,
    pub status_off: &'static str,
    pub status_waiting: &'static str,
    pub status_connected: &'static str,

    pub lbl_assist_power: &'static str,
    pub tip_assist_power: &'static str,
    pub lbl_self_centering: &'static str,
    pub tip_self_centering: &'static str,
    pub lbl_input_curve: &'static str,
    pub tip_input_curve: &'static str,
    pub lbl_wheel_response: &'static str,
    pub tip_wheel_response: &'static str,
    pub lbl_activation_speed: &'static str,
    pub tip_activation_speed: &'static str,
    pub lbl_auto_car_adjust: &'static str,
    pub tip_auto_car_adjust: &'static str,
    pub lbl_carx_override: &'static str,
    pub tip_carx_override: &'static str,
    pub preset_title: &'static str,
    pub preset_load_tip: &'static str,
    pub preset_save_tip: &'static str,
    pub reset_hint: &'static str,

    pub settings_title: &'static str,
    pub nav_telemetry: &'static str,
    pub nav_vibration: &'static str,

    pub telemetry_title: &'static str,
    pub telemetry_desc: &'static str,
    pub telemetry_port_label: &'static str,
    pub telemetry_apply: &'static str,
    pub telemetry_hint: &'static str,
    pub telemetry_connected: &'static str,
    pub telemetry_waiting: &'static str,

    pub vibration_title: &'static str,
    pub vibration_desc: &'static str,
    pub vibration_toggle: &'static str,
    pub vibration_intensity: &'static str,
    pub vibration_intensity_tip: &'static str,
    pub vibration_slot_hint: &'static str,

    pub about_title: &'static str,
    pub about_tagline: &'static str,
    pub about_version_label: &'static str,
    pub about_license: &'static str,
    pub about_repository_label: &'static str,
    pub about_repository_url: &'static str,
    pub about_credits: &'static str,

    pub close: &'static str,
}

const PT_BR: Strings = Strings {
    app_name: "OppLock",
    menu_settings: "Configurações",
    menu_about: "Sobre",

    assist_toggle: "Ativar assistência",
    status_off: "Assistência desligada",
    status_waiting: "Aguardando telemetria",
    status_connected: "Conectado à telemetria",

    lbl_assist_power: "Potência da assistência",
    tip_assist_power: "Força do contra-esterço automático (0 a 100%). Internamente equivale ao ganho de 0 a 120 do assist; valores maiores corrigem a derrapagem mais cedo e com mais firmeza. Com o ajuste automático ligado, o valor é definido por tipo de carro.",
    lbl_self_centering: "Centralização",
    tip_self_centering: "Amortece a rotação do carro como um amortecedor. Mantém a traseira estável e acalma as transições de lado.",
    lbl_input_curve: "Curva de entrada",
    tip_input_curve: "Aplicada apenas durante derrapagens: suaviza o centro do analógico para correções mais finas. 1,0 fica linear; acima disso o centro fica mais preciso.",
    lbl_wheel_response: "Resposta do volante",
    tip_wheel_response: "Como o assistente trata suas correções no meio da derrapagem. 100% passa na hora; valores menores suavizam micro-correções.",
    lbl_activation_speed: "Velocidade de ativação (km/h)",
    tip_activation_speed: "Abaixo desta velocidade o contra-esterço automático é desligado; a ativação sobe suavemente em 25 km/h, mantendo manobras lentas totalmente diretas.",
    lbl_auto_car_adjust: "Ajuste automático por carro",
    tip_auto_car_adjust: "Ajusta a potência pelo tipo de carro: RWD 45%, FWD 40%, AWD 40% e Formula Drift 30%, com margem de ±5% para você ajustar. No AWD a força varia suavemente de 75% a 100% conforme o ângulo da derrapagem.",
    lbl_carx_override: "Contra-esterço soberano",
    tip_carx_override: "Durante a derrapagem, o contra-esterço automático assume o volante: o analógico apontado para dentro da curva é ignorado e o assistente não cede. Fora da derrapagem nada muda.",
    preset_title: "Preset",
    preset_load_tip: "Carregar preset",
    preset_save_tip: "Salvar configuração atual",
    reset_hint: "Duplo clique para restaurar o padrão",

    settings_title: "Configurações",
    nav_telemetry: "Telemetria",
    nav_vibration: "Vibração",

    telemetry_title: "Telemetria",
    telemetry_desc: "Porta UDP em que o OppLock escuta a saída de dados do Forza.",
    telemetry_port_label: "Porta da telemetria",
    telemetry_apply: "Aplicar",
    telemetry_hint: "No Forza Horizon: Configurações > HUD e Jogabilidade > Saída de Dados: LIGADO | IP 127.0.0.1 | mesma porta.",
    telemetry_connected: "Recebendo telemetria",
    telemetry_waiting: "Aguardando telemetria",

    vibration_title: "Vibração",
    vibration_desc: "Repassa a vibração do jogo para o controle físico.",
    vibration_toggle: "Ativar vibração",
    vibration_intensity: "Intensidade",
    vibration_intensity_tip: "Escala a vibração recebida do jogo antes de enviá-la ao controle físico (0 a 100%).",
    vibration_slot_hint: "Dica: para a vibração do Forza chegar ao controle, abra o OppLock antes de conectar o controle físico (o controle virtual precisa ocupar o slot 0 do XInput).",

    about_title: "Sobre",
    about_tagline: "Contra-esterço com force feedback virtual para Forza Horizon.",
    about_version_label: "Versão",
    about_license: "Licença MIT",
    about_repository_label: "Repositório",
    about_repository_url: "https://github.com/minuteman0/OppLock",
    about_credits: "Baseado no projeto OppLock (MIT). Interface minimalista e ajustes personalizados.",

    close: "Fechar",
};

/// Retorna a tabela estática de textos em PT-BR.
pub const fn strings() -> &'static Strings {
    &PT_BR
}
