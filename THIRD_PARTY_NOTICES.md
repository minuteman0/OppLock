# Third-Party Notices

OppLock is licensed under the MIT License (see `LICENSE`). It integrates with or
depends on the following open-source libraries and drivers, each governed by its
respective license:

## Kernel Drivers (Installed Unmodified During Setup)

- **Nefarius ViGEmBus** — BSD 3-Clause License
  - <https://github.com/nefarius/ViGEmBus>
  - Virtual Xbox 360 gamepad bus driver. Redistributed unmodified in the Windows Setup bundle when built with `-DownloadDrivers`.
- **Nefarius HidHide** — BSD 3-Clause License
  - <https://github.com/nefarius/HidHide>
  - Device hiding filter driver controlled via its public `\\.\HidHide` IOCTL interface. Redistributed unmodified in the Windows Setup bundle when built with `-DownloadDrivers`.

## Rust Crate Dependencies

- **`egui` / `eframe`** — MIT / Apache-2.0
- **`windows` (`windows-rs`)** — MIT / Apache-2.0
- **`vigem-client`** — MIT
- **`hidapi`** — MIT (wrapping libhidapi — BSD / GPL / HIDAPI)
- **`rtrb`**, **`triple_buffer`**, **`crossbeam-utils`** — MIT / Apache-2.0 / MPL-2.0
- **`serde`**, **`serde_json`**, **`rustc-hash`**, **`ctrlc`** — MIT / Apache-2.0

## Trademarks & Non-Affiliation

Forza, Forza Horizon, Forza Motorsport, Xbox, and Windows are trademarks of
Microsoft Corporation. OppLock is an independent open-source project and is not
affiliated with, endorsed by, or sponsored by Microsoft Corporation, Xbox Game
Studios, Playground Games, or Turn 10 Studios. OppLock reads only the official
UDP Data Out telemetry broadcast by the game and does not modify game memory or files.
