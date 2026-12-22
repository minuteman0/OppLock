//! Vehicle drivetrain classification, Forza car class labels, and user-extensible
//! `CarCatalog` (supports external JSON objects, structured JSON arrays, and CSV tables).

use rustc_hash::{FxBuildHasher, FxHashMap};
use serde::{Deserialize, Serialize};

/// Vehicle drivetrain classification reported by Forza telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum Drivetrain {
    /// Front-wheel drive (`DrivetrainType == 0`).
    Fwd = 0,
    /// Rear-wheel drive (`DrivetrainType == 1`).
    Rwd = 1,
    /// All-wheel drive (`DrivetrainType == 2`).
    Awd = 2,
    /// Unknown or unavailable drivetrain.
    #[default]
    Unknown = 3,
}

impl Drivetrain {
    /// Converts a Forza `DrivetrainType` integer into a [`Drivetrain`].
    pub const fn from_forza_code(code: i32) -> Self {
        match code {
            0 => Self::Fwd,
            1 => Self::Rwd,
            2 => Self::Awd,
            _ => Self::Unknown,
        }
    }

    /// Short uppercase display name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fwd => "FWD",
            Self::Rwd => "RWD",
            Self::Awd => "AWD",
            Self::Unknown => "---",
        }
    }
}

/// Car kind used by Auto car adjust (drivetrain plus Formula Drift detection).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum CarKind {
    Fwd = 0,
    Rwd = 1,
    Awd = 2,
    FormulaDrift = 3,
    #[default]
    Unknown = 4,
}

impl CarKind {
    /// Maps a Forza drivetrain to a car kind.
    pub const fn from_drivetrain(drivetrain: Drivetrain) -> Self {
        match drivetrain {
            Drivetrain::Fwd => Self::Fwd,
            Drivetrain::Rwd => Self::Rwd,
            Drivetrain::Awd => Self::Awd,
            Drivetrain::Unknown => Self::Unknown,
        }
    }

    /// Returns `true` when the kind is one of the known auto-adjust categories.
    pub const fn is_known(self) -> bool {
        !matches!(self, Self::Unknown)
    }

    /// Short label for diagnostics and UI.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fwd => "FWD",
            Self::Rwd => "RWD",
            Self::Awd => "AWD",
            Self::FormulaDrift => "FD",
            Self::Unknown => "---",
        }
    }

    /// Default shown strength (0-100 scale) for this car kind.
    pub const fn base_shown_strength(self) -> f32 {
        use crate::constants::{
            AUTO_CAR_AWD_SHOWN, AUTO_CAR_FD_SHOWN, AUTO_CAR_FWD_SHOWN, AUTO_CAR_RWD_SHOWN,
        };
        match self {
            Self::Fwd => AUTO_CAR_FWD_SHOWN,
            Self::Rwd | Self::Unknown => AUTO_CAR_RWD_SHOWN,
            Self::Awd => AUTO_CAR_AWD_SHOWN,
            Self::FormulaDrift => AUTO_CAR_FD_SHOWN,
        }
    }
}

/// Case-insensitive ASCII substring check for Formula Drift car names without allocating.
pub fn name_contains_formula_drift(name: &str) -> bool {
    const NEEDLE: &[u8] = b"formula drift";
    let bytes = name.as_bytes();
    if bytes.len() < NEEDLE.len() {
        return false;
    }
    bytes.windows(NEEDLE.len()).any(|window| {
        window
            .iter()
            .zip(NEEDLE.iter())
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
    })
}

/// Built-in Formula Drift car ordinals (used when no external car catalog is present).
pub const FORMULA_DRIFT_ORDINALS: [i32; 13] = [
    2996, 2997, 3000, 3003, 3037, 3232, 3249, 3400, 3411, 3523, 3524, 3551, 3744,
];

/// Returns `true` when the Forza car ordinal is a known Formula Drift car.
pub fn is_formula_drift_ordinal(ordinal: i32) -> bool {
    FORMULA_DRIFT_ORDINALS.contains(&ordinal)
}

/// Maps a Forza `CarClass` integer (`0..=7`) to its display label.
pub const fn class_name(code: i32) -> &'static str {
    match code {
        0 => "D",
        1 => "C",
        2 => "B",
        3 => "A",
        4 => "S1",
        5 => "S2",
        6 => "R",
        7 => "X",
        _ => "?",
    }
}

/// Maps a Forza `DrivetrainType` integer (`0..=2`) to its display label.
pub const fn drivetrain_name(code: i32) -> &'static str {
    Drivetrain::from_forza_code(code).as_str()
}

#[derive(Deserialize)]
struct StructuredCarRow {
    ordinal: u32,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    year: Option<u16>,
    #[serde(default)]
    make: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

/// Lookup table mapping Forza `CarOrdinal` values to user-supplied vehicle display names.
///
/// Designed to be loaded once on startup (e.g., from an optional user file in
/// `%APPDATA%\OppLock\car_catalog.json` or `car_catalog.csv`) and queried only when
/// `CarOrdinal` changes — never on the real-time Control thread.
///
/// When an ordinal is not present in the catalog, the UI cleanly falls back to displaying
/// `Vehicle #<ordinal>` alongside the live `Class`, `PI`, and `Drivetrain` from UDP telemetry.
#[derive(Debug, Clone, Default)]
pub struct CarCatalog {
    cars: FxHashMap<u32, String>,
}

impl CarCatalog {
    /// Creates an empty vehicle catalog.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a catalog directly from `(ordinal, display_name)` pairs.
    pub fn from_entries<'a>(entries: impl IntoIterator<Item = (u32, &'a str)>) -> Self {
        let iter = entries.into_iter();
        let (lower, _) = iter.size_hint();
        let mut cars = FxHashMap::with_capacity_and_hasher(lower, FxBuildHasher);
        for (ordinal, name) in iter {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                cars.insert(ordinal, trimmed.to_string());
            }
        }
        Self { cars }
    }

    /// Parses either a flat JSON object (`{"441": "Car Name"}`) or a structured JSON array
    /// (`[{"ordinal": 441, "year": 2000, "make": "Nissan", "model": "Silvia Spec-R"}]`).
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let trimmed = json.trim_start_matches('\u{feff}').trim();
        if trimmed.starts_with('[') {
            let rows: Vec<StructuredCarRow> = serde_json::from_str(trimmed)?;
            let mut cars = FxHashMap::with_capacity_and_hasher(rows.len(), FxBuildHasher);
            for row in rows {
                let label = if let Some(name) = row.name {
                    name.trim().to_string()
                } else {
                    let mut parts = Vec::with_capacity(3);
                    if let Some(y) = row.year {
                        parts.push(y.to_string());
                    }
                    if let Some(mk) = row.make
                        && !mk.trim().is_empty()
                    {
                        parts.push(mk.trim().to_string());
                    }
                    if let Some(md) = row.model
                        && !md.trim().is_empty()
                    {
                        parts.push(md.trim().to_string());
                    }
                    parts.join(" ")
                };
                if !label.is_empty() {
                    cars.insert(row.ordinal, label);
                }
            }
            return Ok(Self { cars });
        }

        let raw: FxHashMap<String, String> = serde_json::from_str(trimmed)?;
        let mut cars = FxHashMap::with_capacity_and_hasher(raw.len(), FxBuildHasher);
        for (k, v) in raw {
            let name = v.trim();
            if let Ok(ordinal) = k.trim().parse::<u32>()
                && !name.is_empty()
            {
                cars.insert(ordinal, name.to_string());
            }
        }
        Ok(Self { cars })
    }

    /// Parses a simple `ordinal,name` CSV catalog (ignoring header rows and `#` comments).
    pub fn from_csv(csv: &str) -> Self {
        let mut cars = FxHashMap::with_hasher(FxBuildHasher);
        for line in csv.lines() {
            let trimmed = line.trim().trim_start_matches('\u{feff}');
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let Some((ord_str, rest)) = trimmed.split_once(',') else {
                continue;
            };
            let Ok(ordinal) = ord_str.trim().trim_matches('"').parse::<u32>() else {
                continue;
            };
            let name = rest.trim().trim_matches('"').trim();
            if !name.is_empty() {
                cars.insert(ordinal, name.to_string());
            }
        }
        Self { cars }
    }

    /// Inserts or updates a single vehicle entry.
    pub fn insert(&mut self, ordinal: u32, name: impl Into<String>) {
        let name = name.into();
        if !name.trim().is_empty() {
            self.cars.insert(ordinal, name.trim().to_string());
        }
    }

    /// Looks up a car name by Forza `CarOrdinal`.
    pub fn get(&self, ordinal: u32) -> Option<&str> {
        self.cars.get(&ordinal).map(String::as_str)
    }

    /// Number of known car ordinals in the catalog.
    pub fn len(&self) -> usize {
        self.cars.len()
    }

    /// Returns `true` if the catalog has no entries.
    pub fn is_empty(&self) -> bool {
        self.cars.is_empty()
    }
}
