# OppLock

[![CI & Windows Release](https://github.com/minuteman0/OppLock/actions/workflows/ci.yml/badge.svg)](https://github.com/minuteman0/OppLock/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![Platform: Windows x64](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6)
![Rust: 1.85+](https://img.shields.io/badge/Rust-1.85%2B-orange)

**Motor open-source (MIT) de contra-esterço para Forza Horizon (FH6 / FH5 / FH4) no Windows 10/11, escrito em Rust.**

O OppLock lê a telemetria oficial **UDP Data Out** do Forza e aplica uma reimplementação própria, em Rust, da mesma lógica de assistência do FH5 assist: predição de derrapagem, boost inicial, corte em trocas de lado (*swing cut*), amortecimento giroscópico, contra-esterço automático, *yield*, resposta do analógico, *slew/lag* e override estilo CarX. O loop de controle é determinístico a **250 Hz**, com zero alocações por tick.

---

## Interface minimalista (all-black, PT-BR)

### Janela principal

- **Canto superior direito:** bolinha de status + ícone de engrenagem.
  - **Vermelha:** assistência desligada.
  - **Amarela:** assistência ligada, aguardando telemetria do jogo.
  - **Verde:** assistência ligada e recebendo telemetria do Forza.
- **Engrenagem → menu dropdown:** **Configurações** e **Sobre**.
- **Centro:** botão **Ativar assistência**.
- **Ajustes na ordem (valores padrão do programa):**
  1. **Potência da assistência** (`0–100%`, ganho interno `0–120`, padrão **0%**) — força do contra-esterço automático.
  2. **Centralização** (`0–100%`, ganho interno `0–1,5`, padrão **50%**) — amortecimento giroscópico da rotação.
  3. **Curva de entrada** (`0,2–4,0`, padrão **2,0**) — curva do analógico aplicada apenas durante derrapagens.
  4. **Resposta do volante** (`0–100%`, padrão **100%**) — suavização das suas correções no meio da derrapagem.
  5. **Velocidade de ativação (km/h)** (`0–100`, padrão **0 km/h**) — abaixo disso o assistente é desligado; a ativação sobe em uma rampa de 25 km/h.
  6. **Ajuste automático por carro** (padrão **desligado**) — potência por tipo de carro:
     RWD `45%`, FWD `40%`, AWD `40%` e Formula Drift `30%`, com margem de `±5%`;
     no AWD a força varia suavemente de `75%` a `100%` conforme o ângulo da derrapagem.
  7. **Contra-esterço soberano** (padrão **ligado**) — em derrapagem, o contra-esterço
     automático assume o volante: ignora o analógico apontando para dentro da curva e não cede.
     Fora da derrapagem nada muda.
- **Preset** (abaixo dos toggles): ícone de pasta carrega um arquivo `.json` de preset pelo
  diálogo nativo do Windows; ícone de disquete salva a configuração atual. O preset guarda
  todas as configurações visíveis na tela principal: Ativar assistência, os 5 sliders,
  Ajuste automático por carro e Contra-esterço soberano (mais a memória interna por tipo
  de carro usada pelo ajuste automático). Porta UDP, vibração, janela e odômetro não são
  alterados ao carregar um preset.

### Valores fixos internos (não aparecem na tela)

- `steer_lag = 0,04 s`
- `corr_slew = 5,0`
- `game_dz = 25%` (fórmula do FH5 assist: `sinal × (dz + (1 - dz) × |x|)`)
- `yield_mode = "hold"` para o roteamento de botões
- Constantes do modelo: `BETA_GAIN = 7,0`, `TELEMETRY_TAU = 0,04`, `YAW_TAU = 0,012`,
  `STEER_PER_SLIP = 0,234`, `YIELD_STRENGTH = 0,85`, `YIELD_TAU = 0,05`,
  `BRAKE_SUPPRESS = 0,5`, `SLIDE_RAMP = 1,2`, `EARLY_BOOST = 1,6`, `EARLY_KNEE = 0,22`,
  `NOISE_FLOOR = 0,06`, `SWING_CUT = 0,45`, entre outras do modelo do FH5 assist.

### Janela Configurações (segunda janela sobre o programa)

Menu lateral esquerdo com apenas:

- **Telemetria** — porta UDP em que o OppLock escuta a saída de dados do Forza (padrão `20777`).
- **Vibração** — botão liga/desliga e slider de intensidade `0–100%` para o repasse da vibração do jogo ao controle físico.

### Janela Sobre

Nome, versão, licença MIT, link do repositório e créditos.

> Tema all-black fixo por enquanto (o tema branco fica para o futuro). O restante
> (presets, sliders avançados de FFB, trigger haptics, backend de entrada, HidHide,
> taxa do loop, idioma, CSV e diagnóstico) foi removido da interface e fica fixo nos
> padrões internos do motor.

---

## Configuração da telemetria no Forza

Em **Configurações → HUD e Jogabilidade → Saída de Dados**:

| Configuração | Valor |
|---|---|
| **Saída de Dados** | `LIGADO` |
| **IP de Saída de Dados** | `127.0.0.1` |
| **Porta de Saída de Dados** | `20777` *(configurável em Configurações → Telemetria)* |

Formato **Dash** (pacote de 324 bytes).

---

## Ordem de inicialização recomendada

1. Abra o **OppLock** primeiro.
2. Conecte o controle físico (o OppLock oculta o controle físico do jogo via HidHide e cria o controle virtual).
3. Abra o **Forza Horizon** e dirija.

> **Dica de vibração:** o Forza envia a vibração para o slot 0 do XInput. Abrir o
> OppLock antes de conectar o controle físico faz o controle virtual ocupar o slot 0,
> permitindo que a vibração do jogo chegue ao seu controle.

---

## Compilação

```powershell
cargo test --workspace
cargo build --release -p opplock-ui -p opplock-engine
```

Os binários ficam em `target\release\opplock.exe` e `target\release\opplock-cli.exe`.

### Flags de CLI (`opplock.exe` e `opplock-cli.exe`)

```powershell
# Pré-visualização com telemetria sintética (sem Forza nem drivers)
opplock.exe --dry-run --synthetic

# Verificar ViGEmBus e HidHide
opplock.exe --check-drivers

# Criador de perfil de jitter headless
opplock-cli.exe --dry-run --synthetic --hz 250 --pacing ultra --duration 5
```

Flags suportadas: `--dry-run`, `--synthetic`, `--hz <60|125|250|500>`,
`--pacing <eco|balanced|ultra>`, `--port <u16>`, `--check-drivers`,
`--heal-usb-only`, `--auto-heal`, `--help`.

---

## Licença

MIT — veja [`LICENSE`](LICENSE).
