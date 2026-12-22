# OppLock

[![CI & Windows Release](https://github.com/minuteman0/OppLock/actions/workflows/ci.yml/badge.svg)](https://github.com/minuteman0/OppLock/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![Platform: Windows x64](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6)
![Rust: 1.85+](https://img.shields.io/badge/Rust-1.85%2B-orange)

**Motor open-source (MIT) de contra-esterço com Force Feedback virtual para Forza Horizon (FH6 / FH5 / FH4) no Windows 10/11, escrito em Rust.**

O OppLock lê a telemetria oficial **UDP Data Out** do Forza e simula um **volante FFB virtual de 2ª ordem** (inércia, torque de autoalinhamento, amortecimento giroscópico, resposta do piloto e velocidade mínima) em um loop de controle determinístico de **250 Hz** com zero alocações por tick. Em vez de correções bruscas no analógico, o stick esquerdo se comporta como um volante real que se alinha sozinho nas derrapagens.

---

## Interface minimalista (all-black, PT-BR)

### Janela principal

- **Canto superior direito:** bolinha de status + ícone de engrenagem.
  - **Vermelha:** assistência desligada.
  - **Amarela:** assistência ligada, aguardando telemetria do jogo.
  - **Verde:** assistência ligada e recebendo telemetria do Forza.
- **Engrenagem → menu dropdown:** **Configurações** e **Sobre**.
- **Centro:** botão **Ativar assistência**.
- **Ajustes na ordem:**
  1. **Potência da assistência** (`0–100%`) — força do contra-esterço automático.
  2. **Centralização** (`0–100%`) — amortecimento giroscópico da rotação.
  3. **Curva de entrada** (`1,00–2,50`) — curva do analógico durante derrapagens.
  4. **Resposta do volante** (`0–100%`) — resposta às suas correções no drift.
  5. **Velocidade de ativação (km/h)** (`0–120`) — abaixo disso o FFB é desligado.
  6. **Ajuste automático por carro** — adapta a potência pela tração detectada:
     RWD `100%`, FWD `75%`, AWD `85% → 100%` conforme o ângulo da derrapagem
     (com memória da última tração conhecida).
  7. **Contra-esterço soberano** — em derrapagem, o contra-esterço automático assume
     o volante: ignora o analógico apontando para dentro da curva e não cede.
     Fora da derrapagem nada muda.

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
