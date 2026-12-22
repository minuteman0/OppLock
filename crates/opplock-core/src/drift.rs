//! Clean, zero-allocation live drift tracker and persistent `f64` drift odometer.

use crate::constants::{
    DRIFT_ENTER_ANGLE_DEG, DRIFT_ENTER_SPEED_MPS, DRIFT_EXIT_ANGLE_DEG, DRIFT_EXIT_SPEED_MPS,
    DRIFT_GRACE_NS,
};
use crate::telemetry::DriftInput;

/// Live drift metrics snapshot published to the HUD.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[repr(C)]
pub struct DriftSnapshot {
    /// Persistent cumulative drift distance in meters.
    pub odometer_m: f64,
    /// Distance covered in the current (or most recent) drift run in meters.
    pub run_distance_m: f64,
    /// Current signed drift angle in degrees.
    pub current_angle_deg: f32,
    /// Peak absolute drift angle observed during the current run in degrees.
    pub peak_angle_deg: f32,
    /// Elapsed duration of the current drift run in seconds.
    pub duration_s: f32,
    /// Number of left/right drift transitions chained during the current run.
    pub transitions: u32,
    /// Active drift direction (`-1` left, `0` none, `+1` right).
    pub direction: i8,
    /// Whether the car is currently in an active drift chain.
    pub active: bool,
}

/// Zero-allocation drift state machine owned by the UDP telemetry thread.
#[derive(Debug, Clone, Copy, Default)]
pub struct DriftTracker {
    odometer_m: f64,
    run_distance_m: f64,
    run_start_ns: u64,
    grace_start_ns: u64,
    last_update_ns: u64,
    current_angle_deg: f32,
    peak_angle_deg: f32,
    duration_s: f32,
    transitions: u32,
    direction: i8,
    active: bool,
    in_grace: bool,
    has_last_update: bool,
}

impl DriftTracker {
    /// Creates a new tracker seeded with a persisted odometer distance (meters).
    pub fn new(initial_odometer_m: f64) -> Self {
        let odometer_m = if initial_odometer_m.is_finite() && initial_odometer_m >= 0.0 {
            initial_odometer_m
        } else {
            0.0
        };
        Self {
            odometer_m,
            ..Self::default()
        }
    }

    /// Updates drift state from the latest telemetry packet and returns a [`DriftSnapshot`].
    #[inline]
    pub fn update(&mut self, input: DriftInput, is_race_on: bool, now_ns: u64) -> DriftSnapshot {
        let dt_s = if self.has_last_update {
            let delta_ns = now_ns.saturating_sub(self.last_update_ns);
            ((delta_ns as f64) * 1e-9).clamp(0.0, 0.25)
        } else {
            0.0
        };
        self.last_update_ns = now_ns;
        self.has_last_update = true;

        let angle_deg = if input.angle_deg.is_finite() {
            input.angle_deg
        } else {
            0.0
        };
        let speed_mps = if input.speed_mps.is_finite() {
            input.speed_mps.max(0.0)
        } else {
            0.0
        };
        self.current_angle_deg = angle_deg;

        if !is_race_on {
            self.active = false;
            self.in_grace = false;
            self.direction = 0;
            return self.snapshot();
        }

        let abs_angle = angle_deg.abs();

        if self.active {
            let step_dist = f64::from(speed_mps) * dt_s;
            self.run_distance_m += step_dist;
            self.odometer_m += step_dist;
            self.duration_s = (now_ns.saturating_sub(self.run_start_ns) as f64 * 1e-9) as f32;

            if abs_angle < DRIFT_EXIT_ANGLE_DEG || speed_mps < DRIFT_EXIT_SPEED_MPS {
                if !self.in_grace {
                    self.in_grace = true;
                    self.grace_start_ns = now_ns;
                } else if now_ns.saturating_sub(self.grace_start_ns) > DRIFT_GRACE_NS {
                    self.active = false;
                    self.in_grace = false;
                    self.direction = 0;
                }
            } else {
                self.in_grace = false;
                if abs_angle > self.peak_angle_deg {
                    self.peak_angle_deg = abs_angle;
                }

                if abs_angle >= DRIFT_ENTER_ANGLE_DEG {
                    let new_dir = if angle_deg >= 0.0 { 1 } else { -1 };
                    if self.direction != 0 && new_dir != self.direction {
                        self.transitions = self.transitions.saturating_add(1);
                    }
                    self.direction = new_dir;
                }
            }
        } else if abs_angle >= DRIFT_ENTER_ANGLE_DEG && speed_mps >= DRIFT_ENTER_SPEED_MPS {
            self.active = true;
            self.in_grace = false;
            self.direction = if angle_deg >= 0.0 { 1 } else { -1 };
            self.peak_angle_deg = abs_angle;
            self.transitions = 0;
            self.run_distance_m = 0.0;
            self.duration_s = 0.0;
            self.run_start_ns = now_ns;
        }

        self.snapshot()
    }

    /// Resets the current run metrics while preserving the cumulative odometer.
    pub fn reset_run(&mut self) {
        self.active = false;
        self.in_grace = false;
        self.direction = 0;
        self.current_angle_deg = 0.0;
        self.peak_angle_deg = 0.0;
        self.duration_s = 0.0;
        self.transitions = 0;
        self.run_distance_m = 0.0;
    }

    /// Resets the persistent odometer to zero.
    pub fn reset_odometer(&mut self) {
        self.odometer_m = 0.0;
    }

    /// Current cumulative drift odometer in meters.
    #[inline]
    pub const fn odometer_m(&self) -> f64 {
        self.odometer_m
    }

    /// Builds a read-only [`DriftSnapshot`] of the current tracker state.
    #[inline]
    pub const fn snapshot(&self) -> DriftSnapshot {
        DriftSnapshot {
            odometer_m: self.odometer_m,
            run_distance_m: self.run_distance_m,
            current_angle_deg: self.current_angle_deg,
            peak_angle_deg: self.peak_angle_deg,
            duration_s: self.duration_s,
            transitions: self.transitions,
            direction: self.direction,
            active: self.active,
        }
    }
}
