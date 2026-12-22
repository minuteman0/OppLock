# OppLock

[![CI & Windows Release](https://github.com/minuteman0/OppLock/actions/workflows/ci.yml/badge.svg)](https://github.com/minuteman0/OppLock/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![Platform: Windows x64](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6)
![Rust: 1.85+](https://img.shields.io/badge/Rust-1.85%2B-orange)

**Open-source (MIT), real-time Virtual Force-Feedback (FFB) countersteer engine for Forza Horizon (FH6 / FH5 / FH4) on Windows 10/11, written in Rust.**

OppLock reads Forza's official **UDP Data Out** telemetry stream and simulates a physical **2nd-order Virtual FFB Steering Wheel** (rotational inertia, self-aligning caster torque, yaw gyro damping, critical damping, and driver hand grip) on a deterministic **60–500 Hz** lock-free control loop. Instead of jerky script offsets, your gamepad left stick feels like holding a real force-feedback wheel that naturally self-aligns into slides while letting your thumb override or modulate angle at any time.

---

## Highlights

- **Original 2nd-Order EPS Steering Rack & Tire-Alignment Wheel:** Classical rotational mechanics with road velocity-aligned self-aligning equilibrium, biomechanical variable hand impedance (relaxed palms for free countersteer, firm grip for effortless initiation), pneumatic trail collapse, per-axle oversteer/understeer tire-slip balance, UDP latency lead prediction, automatic critical damping (`ζ = 0.94`), hydraulic rack viscosity, and C1-smooth Forza deadzone compensation (`24%` default).
- **Deterministic Real-Time Engine:** 5-thread lock-free Rust architecture (`TripleBuffer`, `rtrb` SPSC rings, 64-byte cache-line-aligned atomics) with **0 heap allocations per tick** and **< 20 µs** compute latency.
- **Live Rate & Precision Controls:** Switch between **60 / 125 / 250 / 500 Hz** and timer precision (**Eco 0 µs / Balanced 150 µs / Ultra 500 µs**) live with zero restart.
- **4-Channel Rumble & Telemetry Trigger Haptics:** Passes Forza force-feedback motor vibration back to your physical controller and synthesizes **LT/L2 brake-lockup** and **RT/R2 wheelspin** feedback from Forza's 60 Hz per-wheel slip telemetry on Xbox One/Series (*WGI Impulse Triggers*) and Sony DualSense (*Adaptive Triggers*), shaped by an integer-native 32-level **≤ 25 Hz** shaper with 16 ms fast-edge onset and instant all-zero silence.
- **Native Windows Hardware Layer (Zero Subprocesses):** Talks directly to `\\.\HidHide` via `DeviceIoControl`, `ViGEmBus` via `vigem-client`, `XInput` + `WGI` + native `hidapi` (Xbox, DualShock 4, DualSense), and `CfgMgr32` positive bus classification + `IOCTL_USB_HUB_CYCLE_PORT` — never spawns `powershell.exe`, `cmd.exe`, `pnputil.exe`, or `HidHideCLI.exe`.
- **Least-Privilege & Crash-Safe:** Everyday launches run `asInvoker` (zero UAC prompts). RAII `HidHideGuard` + emergency hooks + PID-liveness-aware crash-recovery journal (`cloak_journal.json`) ensure your physical pad is never left hidden.
- **Sleek Native Desktop UI (`egui`):** Dark/Light themes, **EN** & **PT-BR** localization, real-time Raw Stick vs Virtual Wheel visualizer, live Caster/Yaw torque meters, drift telemetry tiles, per-drivetrain (`RWD / AWD / FWD`) overrides, optional user vehicle catalog (`%APPDATA%\OppLock\car_catalog.json` or `.csv`), and live 32-bucket latency histograms.

---

## Quick Start

### 1. Install OppLock

Download and run **`OppLock-<version>-Setup-x64.exe`** from [GitHub Releases](https://github.com/minuteman0/OppLock/releases).
The Setup wizard elevates once to install OppLock into `%ProgramFiles%\OppLock\` and silently installs the unmodified open-source Nefarius **ViGEmBus** and **HidHide** drivers if not already present.

### 2. Enable Telemetry in Forza Horizon

In Forza Horizon, open **Settings → HUD and Gameplay** and set:

| Setting | Value |
|---|---|
| **Data Out** | `ON` |
| **Data Out IP Address** | `127.0.0.1` |
| **Data Out IP Port** | `21337` *(configurable live in OppLock Settings)* |

### 3. Launch Order (Recommended)

1. Connect your physical controller (Xbox, DualShock 4, or DualSense — wired or Bluetooth).
2. Open **OppLock** first (physical controllers are cloaked immediately via `HidHide`).
3. Launch **Forza Horizon** and drive!

*(If you opened Forza first, OppLock detects the late cloak order and offers a one-click **Elevate & Heal USB** button to re-enumerate your USB controller without restarting the game.)*

---

## Virtual FFB Tuning Guide

| Control | Default | Effect |
|---|---|---|
| **Self-Align** | `72%` | How strongly the virtual front wheels align with the road velocity vector during a slide (automatically softens in heavy front-axle understeer). |
| **Yaw Stability** | `68%` | Gyroscopic stabilization opposing rapid rear-end yaw rotation. Calms snap transitions and prevents spinouts. |
| **Rack Feel** | `40%` | Drift-regime EPS rack weight and hydraulic unwind damping. Straight-line driving stays crisp and 1:1 regardless of weight. |
| **Game Deadzone** | `24%` | Matches Forza's default 24% Steering Axis Deadzone Inside so small countersteer angles are never swallowed by the game (set to `0%` if you zeroed it in Forza). |

Fine-tuning controls (**Driver Authority**, **Min Speed**, **UDP Lead Time**, **Brake Release**, **Drift Stick Expo**, **Speed Sensitivity**) live under **Settings → Advanced FFB Dynamics**. Built-in presets (**Balanced**, **Drift Smooth**, **Drift Snappy**, **Grip / Touge**) are included, plus unlimited custom presets and optional per-drivetrain overrides (`RWD`, `AWD`, `FWD`). Double-click any slider or label to reset it to default.

---

## CLI Flags (`opplock.exe` & `opplock-cli.exe`)

```powershell
# Launch GUI in synthetic drift preview mode (no Forza or drivers required)
opplock.exe --dry-run --synthetic

# Probe installed ViGEmBus & HidHide kernel drivers
opplock.exe --check-drivers

# Run headless real-time jitter profiler for 5 seconds at 250 Hz Ultra
opplock-cli.exe --dry-run --synthetic --hz 250 --pacing ultra --duration 5
```

Supported flags: `--dry-run`, `--synthetic`, `--hz <60|125|250|500>`, `--pacing <eco|balanced|ultra>`, `--port <u16>`, `--check-drivers`, `--heal-usb-only`, `--auto-heal`, `--help`.

---

## Building from Source (Windows 10/11 x64)

Requirements: Rust `1.85+` (`x86_64-pc-windows-msvc`), Windows 10/11 SDK (`rc.exe`), and optionally [NSIS 3](https://nsis.sourceforge.io/) for building the Setup installer.

```powershell
# Verify formatting, strict Clippy lints, and all unit/zero-alloc/jitter/audit tests
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Run GUI locally with synthetic drift telemetry
cargo run -p opplock-ui -- --dry-run --synthetic

# Build verified release binaries + standalone NSIS Setup installer + SHA256SUMS.txt
.\scripts\build-release.ps1 -DownloadDrivers
```

---

## Workspace Layout

| Path | Responsibility |
|---|---|
| [`crates/opplock-core`](crates/opplock-core) | Platform-independent 2nd-order Virtual FFB Wheel physics, Forza 324B Dash UDP parser, 4-channel trigger haptics shaper, drift tracker, and config/presets (zero-alloc hot path). |
| [`crates/opplock-win`](crates/opplock-win) | Native Windows hardware layer: `\\.\HidHide` IOCTL cloaking with RAII guard & crash-recovery journal, `ViGEmBus` virtual Xbox 360 output, `XInput` / `WGI` / `hidapi` input & rumble, `CfgMgr32` USB bus classification, and high-res QPC pacing. |
| [`crates/opplock-engine`](crates/opplock-engine) | 5-thread lock-free real-time runtime (`TripleBuffer`, `rtrb` SPSC rings, 64-byte padded atomics), UDP listener, supervisor, rumble worker, I/O worker, and `opplock-cli` profiler. |
| [`crates/opplock-ui`](crates/opplock-ui) | Native `egui` / `eframe` desktop GUI (`opplock.exe`) with Dark/Light themes, EN & PT-BR localization, live wheel/torque visualizers, and embedded `asInvoker` Win32 manifest & resources. |
| [`installer`](installer) | NSIS 3 Windows x64 Setup script (`OppLock.nsi`) and SHA-256-pinned driver manifest (`drivers-manifest.json`). |
| [`scripts/build-release.ps1`](scripts/build-release.ps1) | Reproducible release pipeline: test gates, PE metadata & manifest verification, driver download/verification, NSIS packaging, and `SHA256SUMS.txt` generation. |

---

## License & Attribution

MIT License — see [`LICENSE`](LICENSE) and [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
OppLock is an independent open-source project and is not affiliated with Microsoft, Playground Games, or Turn 10 Studios.
