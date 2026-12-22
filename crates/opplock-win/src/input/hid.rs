//! Native `hidapi` gamepad reader and rumble writer (Xbox HID, `DualShock` 4, `DualSense`).
//!
//! All per-tick `poll()` and `set_rumble()` operations operate strictly on fixed stack/inline
//! buffers with zero heap allocations, draining queued reports to the latest sample.

use hidapi::{HidApi, HidDevice};
use opplock_core::constants::{
    XINPUT_A, XINPUT_B, XINPUT_BACK, XINPUT_DPAD_DOWN, XINPUT_DPAD_LEFT, XINPUT_DPAD_RIGHT,
    XINPUT_DPAD_UP, XINPUT_GUIDE, XINPUT_LB, XINPUT_LEFT_THUMB, XINPUT_RB, XINPUT_RIGHT_THUMB,
    XINPUT_START, XINPUT_X, XINPUT_Y,
};
use opplock_core::{HapticBackend, RawGamepadInput};

use crate::error::{WinError, WinResult};

/// Microsoft USB vendor ID.
pub const VID_MICROSOFT: u16 = 0x045E;
/// Sony Interactive Entertainment USB vendor ID.
pub const VID_SONY: u16 = 0x054C;

/// HID Generic Desktop usage page.
pub const HID_USAGE_PAGE_GENERIC_DESKTOP: u16 = 0x01;
/// HID Joystick usage ID.
pub const HID_USAGE_JOYSTICK: u16 = 0x04;
/// HID Gamepad usage ID.
pub const HID_USAGE_GAMEPAD: u16 = 0x05;

/// Recognized native HID gamepad wire protocols.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HidProtocol {
    XboxHid,
    DualShock4Usb,
    DualShock4Bt,
    DualSenseUsb,
    DualSenseBt,
}

/// Metadata for a discovered native HID gamepad.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidDeviceSummary {
    pub path: String,
    pub product_name: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub protocol: HidProtocol,
}

/// Classifies a `(vendor_id, product_id)` pair into a supported [`HidProtocol`].
///
/// For Bluetooth-capable Sony controllers, the caller may refine USB vs BT once the first
/// report ID (`0x01` vs `0x11` / `0x31`) or interface number (`-1` on BT) is observed.
pub const fn classify_hid_device(vid: u16, pid: u16, is_bluetooth: bool) -> Option<HidProtocol> {
    match (vid, pid) {
        (VID_SONY, 0x05C4 | 0x09CC | 0x0BA0) => {
            if is_bluetooth {
                Some(HidProtocol::DualShock4Bt)
            } else {
                Some(HidProtocol::DualShock4Usb)
            }
        }
        (VID_SONY, 0x0CE6 | 0x0DF2) => {
            if is_bluetooth {
                Some(HidProtocol::DualSenseBt)
            } else {
                Some(HidProtocol::DualSenseUsb)
            }
        }
        (
            VID_MICROSOFT,
            0x02D1 | 0x02DD | 0x02E3 | 0x02EA | 0x02FD | 0x02FF | 0x0B00 | 0x0B05 | 0x0B12 | 0x0B13
            | 0x0B20 | 0x0B22,
        ) => Some(HidProtocol::XboxHid),
        _ => None,
    }
}

/// Converts an unsigned 8-bit stick axis (`0..=255`, center `128`) into signed `i16`.
#[inline]
pub const fn u8_axis_to_i16(raw: u8, invert: bool) -> i16 {
    let centered = (raw as i32) - 128; // -128..=127
    let scaled = if centered >= 0 {
        (centered * 32767) / 127
    } else {
        (centered * 32767) / 128
    };
    let val = if invert { -scaled } else { scaled };
    if val > 32767 {
        32767
    } else if val < -32767 {
        -32767
    } else {
        val as i16
    }
}

/// Converts an unsigned 16-bit stick axis (`0..=65535`, center `32768`) into signed `i16`.
#[inline]
pub const fn u16_axis_to_i16(raw: u16, invert: bool) -> i16 {
    let centered = (raw as i32) - 32768; // -32768..=32767
    let clamped = if centered < -32767 { -32767 } else { centered };
    let val = if invert { -clamped } else { clamped };
    val as i16
}

/// Decodes a standard 8-way HID hat switch (`0=N, 1=NE, ..., 7=NW`, `>=8=neutral`) into `XInput` D-Pad bits.
#[inline]
pub const fn decode_hat_0_based(hat: u8) -> u16 {
    match hat & 0x0F {
        0 => XINPUT_DPAD_UP,
        1 => XINPUT_DPAD_UP | XINPUT_DPAD_RIGHT,
        2 => XINPUT_DPAD_RIGHT,
        3 => XINPUT_DPAD_DOWN | XINPUT_DPAD_RIGHT,
        4 => XINPUT_DPAD_DOWN,
        5 => XINPUT_DPAD_DOWN | XINPUT_DPAD_LEFT,
        6 => XINPUT_DPAD_LEFT,
        7 => XINPUT_DPAD_UP | XINPUT_DPAD_LEFT,
        _ => 0,
    }
}

/// Decodes a 1-based HID hat switch (`1=N, 2=NE, ..., 8=NW`, `0=neutral`, used by Xbox HID) into `XInput` D-Pad bits.
#[inline]
pub const fn decode_hat_1_based(hat: u8) -> u16 {
    match hat & 0x0F {
        1 => XINPUT_DPAD_UP,
        2 => XINPUT_DPAD_UP | XINPUT_DPAD_RIGHT,
        3 => XINPUT_DPAD_RIGHT,
        4 => XINPUT_DPAD_DOWN | XINPUT_DPAD_RIGHT,
        5 => XINPUT_DPAD_DOWN,
        6 => XINPUT_DPAD_DOWN | XINPUT_DPAD_LEFT,
        7 => XINPUT_DPAD_LEFT,
        8 => XINPUT_DPAD_UP | XINPUT_DPAD_LEFT,
        _ => 0,
    }
}

/// Decodes a Windows Xbox One / Series Bluetooth or USB HID input report (report ID `0x01`, `>= 16` bytes).
pub fn decode_xbox_hid_report(buf: &[u8]) -> Option<RawGamepadInput> {
    if buf.len() < 16 || buf[0] != 0x01 {
        return None;
    }

    let lx = u16::from_le_bytes([buf[1], buf[2]]);
    let ly = u16::from_le_bytes([buf[3], buf[4]]);
    let rx = u16::from_le_bytes([buf[5], buf[6]]);
    let ry = u16::from_le_bytes([buf[7], buf[8]]);

    // Xbox HID reports 10-bit triggers (0..=1023) in little-endian u16 fields.
    let lt_raw = u16::from_le_bytes([buf[9], buf[10]]).min(1023);
    let rt_raw = u16::from_le_bytes([buf[11], buf[12]]).min(1023);
    let left_trigger = (lt_raw >> 2) as u8;
    let right_trigger = (rt_raw >> 2) as u8;

    let mut buttons = decode_hat_1_based(buf[13]);
    let b0 = buf[14];
    let b1 = buf[15];

    if (b0 & 0x01) != 0 {
        buttons |= XINPUT_A;
    }
    if (b0 & 0x02) != 0 {
        buttons |= XINPUT_B;
    }
    if (b0 & 0x08) != 0 {
        buttons |= XINPUT_X;
    }
    if (b0 & 0x10) != 0 {
        buttons |= XINPUT_Y;
    }
    if (b0 & 0x40) != 0 {
        buttons |= XINPUT_LB;
    }
    if (b0 & 0x80) != 0 {
        buttons |= XINPUT_RB;
    }

    if (b1 & 0x04) != 0 {
        buttons |= XINPUT_BACK;
    }
    if (b1 & 0x08) != 0 {
        buttons |= XINPUT_START;
    }
    if (b1 & 0x10) != 0 {
        buttons |= XINPUT_GUIDE;
    }
    if (b1 & 0x20) != 0 {
        buttons |= XINPUT_LEFT_THUMB;
    }
    if (b1 & 0x40) != 0 {
        buttons |= XINPUT_RIGHT_THUMB;
    }

    Some(RawGamepadInput {
        buttons,
        thumb_lx: u16_axis_to_i16(lx, false),
        thumb_ly: u16_axis_to_i16(ly, true),
        thumb_rx: u16_axis_to_i16(rx, false),
        thumb_ry: u16_axis_to_i16(ry, true),
        left_trigger,
        right_trigger,
    })
}

/// Decodes a Sony `DualShock` 4 input report (USB `0x01` or Bluetooth `0x11`).
pub fn decode_ds4_report(buf: &[u8]) -> Option<RawGamepadInput> {
    if buf.is_empty() {
        return None;
    }
    let off = match buf[0] {
        0x01 => 1usize,
        0x11 => 3usize,
        _ => return None,
    };
    if buf.len() < off + 9 {
        return None;
    }

    let lx = buf[off];
    let ly = buf[off + 1];
    let rx = buf[off + 2];
    let ry = buf[off + 3];
    let b0 = buf[off + 4];
    let b1 = buf[off + 5];
    let b2 = buf[off + 6];
    let left_trigger = buf[off + 7];
    let right_trigger = buf[off + 8];

    let mut buttons = decode_hat_0_based(b0 & 0x0F);
    // Sony face buttons mapped to Xbox layout: Cross->A, Circle->B, Square->X, Triangle->Y.
    if (b0 & 0x10) != 0 {
        buttons |= XINPUT_X;
    }
    if (b0 & 0x20) != 0 {
        buttons |= XINPUT_A;
    }
    if (b0 & 0x40) != 0 {
        buttons |= XINPUT_B;
    }
    if (b0 & 0x80) != 0 {
        buttons |= XINPUT_Y;
    }

    if (b1 & 0x01) != 0 {
        buttons |= XINPUT_LB;
    }
    if (b1 & 0x02) != 0 {
        buttons |= XINPUT_RB;
    }
    if (b1 & 0x10) != 0 {
        buttons |= XINPUT_BACK;
    }
    if (b1 & 0x20) != 0 {
        buttons |= XINPUT_START;
    }
    if (b1 & 0x40) != 0 {
        buttons |= XINPUT_LEFT_THUMB;
    }
    if (b1 & 0x80) != 0 {
        buttons |= XINPUT_RIGHT_THUMB;
    }
    if (b2 & 0x01) != 0 {
        buttons |= XINPUT_GUIDE;
    }

    Some(RawGamepadInput {
        buttons,
        thumb_lx: u8_axis_to_i16(lx, false),
        thumb_ly: u8_axis_to_i16(ly, true),
        thumb_rx: u8_axis_to_i16(rx, false),
        thumb_ry: u8_axis_to_i16(ry, true),
        left_trigger,
        right_trigger,
    })
}

/// Decodes a Sony `DualSense` (PS5) input report (USB `0x01` or Bluetooth `0x31`).
pub fn decode_dualsense_report(buf: &[u8]) -> Option<RawGamepadInput> {
    if buf.is_empty() {
        return None;
    }
    // USB `0x01` has 64 bytes with sticks at offset 1 and triggers at 5/6, buttons at 8/9/10.
    // Bluetooth full report `0x31` shifts payload by +1 byte (sticks at 2, triggers at 6/7, buttons at 9/10/11).
    // Bluetooth short report `0x01` (10 bytes, before extended BT mode is enabled) matches DS4 USB layout!
    if buf[0] == 0x01 && buf.len() < 11 {
        return decode_ds4_report(buf);
    }

    let off = match buf[0] {
        0x01 => 1usize,
        0x31 => 2usize,
        _ => return None,
    };
    if buf.len() < off + 10 {
        return None;
    }

    let lx = buf[off];
    let ly = buf[off + 1];
    let rx = buf[off + 2];
    let ry = buf[off + 3];
    let left_trigger = buf[off + 4];
    let right_trigger = buf[off + 5];
    // buf[off + 6] is sequence counter.
    let b0 = buf[off + 7];
    let b1 = buf[off + 8];
    let b2 = buf[off + 9];

    let mut buttons = decode_hat_0_based(b0 & 0x0F);
    if (b0 & 0x10) != 0 {
        buttons |= XINPUT_X;
    }
    if (b0 & 0x20) != 0 {
        buttons |= XINPUT_A;
    }
    if (b0 & 0x40) != 0 {
        buttons |= XINPUT_B;
    }
    if (b0 & 0x80) != 0 {
        buttons |= XINPUT_Y;
    }

    if (b1 & 0x01) != 0 {
        buttons |= XINPUT_LB;
    }
    if (b1 & 0x02) != 0 {
        buttons |= XINPUT_RB;
    }
    if (b1 & 0x10) != 0 {
        buttons |= XINPUT_BACK;
    }
    if (b1 & 0x20) != 0 {
        buttons |= XINPUT_START;
    }
    if (b1 & 0x40) != 0 {
        buttons |= XINPUT_LEFT_THUMB;
    }
    if (b1 & 0x80) != 0 {
        buttons |= XINPUT_RIGHT_THUMB;
    }
    if (b2 & 0x01) != 0 {
        buttons |= XINPUT_GUIDE;
    }

    Some(RawGamepadInput {
        buttons,
        thumb_lx: u8_axis_to_i16(lx, false),
        thumb_ly: u8_axis_to_i16(ly, true),
        thumb_rx: u8_axis_to_i16(rx, false),
        thumb_ry: u8_axis_to_i16(ry, true),
        left_trigger,
        right_trigger,
    })
}

/// Computes standard IEEE 802.3 CRC-32 seeded with a Bluetooth HID report header byte (e.g., `0xA2`).
pub fn sony_bt_crc32(seed_byte: u8, payload: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in core::iter::once(seed_byte).chain(payload.iter().copied()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Builds a `DualShock` 4 rumble HID output report into `out`, returning the packet length.
pub fn build_ds4_rumble_report(left: u8, right: u8, bluetooth: bool, out: &mut [u8; 78]) -> usize {
    out.fill(0);
    if bluetooth {
        out[0] = 0x11;
        out[1] = 0xC0;
        out[2] = 0x00;
        out[3] = 0x01; // Enable rumble update.
        out[6] = right;
        out[7] = left;
        let crc = sony_bt_crc32(0xA2, &out[..74]);
        out[74..78].copy_from_slice(&crc.to_le_bytes());
        78
    } else {
        out[0] = 0x05;
        out[1] = 0x01; // Enable rumble update.
        out[4] = right;
        out[5] = left;
        32
    }
}

/// `DualSense` Adaptive Trigger mode: off / released (no resistance).
pub const DUALSENSE_TRIGGER_MODE_OFF: u8 = 0x05;
/// `DualSense` Adaptive Trigger mode: continuous resistance from start position.
pub const DUALSENSE_TRIGGER_MODE_CONTINUOUS: u8 = 0x01;
/// `DualSense` Adaptive Trigger mode: oscillating vibration from start position.
pub const DUALSENSE_TRIGGER_MODE_VIBRATION: u8 = 0x06;

/// Encodes an 11-byte `DualSense` `L2` (left trigger) Adaptive Trigger block for brake lockup / ABS.
///
/// When `intensity == 0`, emits [`DUALSENSE_TRIGGER_MODE_OFF`] so the trigger returns cleanly to
/// free travel. When active, emits progressive ABS pulse vibration (`0x06`, `22..=38 Hz`).
#[inline]
pub fn encode_dualsense_brake_trigger(intensity: u8, block: &mut [u8; 11]) {
    block.fill(0);
    if intensity == 0 {
        block[0] = DUALSENSE_TRIGGER_MODE_OFF;
        return;
    }
    block[0] = DUALSENSE_TRIGGER_MODE_VIBRATION;
    block[1] = 0x20; // Start position early in brake travel (~12.5%)
    block[2] = intensity; // Amplitude (0..=255)
    block[3] = 22 + ((u16::from(intensity) * 16) / 255) as u8; // ABS pulse frequency (22..=38 Hz)
}

/// Encodes an 11-byte `DualSense` `R2` (right trigger) Adaptive Trigger block for throttle wheelspin.
///
/// When `intensity == 0`, emits [`DUALSENSE_TRIGGER_MODE_OFF`]. When active, emits progressive
/// high-frequency wheelspin vibration (`0x06`, `30..=50 Hz`).
#[inline]
pub fn encode_dualsense_throttle_trigger(intensity: u8, block: &mut [u8; 11]) {
    block.fill(0);
    if intensity == 0 {
        block[0] = DUALSENSE_TRIGGER_MODE_OFF;
        return;
    }
    block[0] = DUALSENSE_TRIGGER_MODE_VIBRATION;
    block[1] = 0x28; // Start position (~16% throttle travel)
    block[2] = intensity; // Amplitude (0..=255)
    block[3] = 30 + ((u16::from(intensity) * 20) / 255) as u8; // Wheelspin vibration (30..=50 Hz)
}

/// Builds a `DualSense` (PS5) HID output report driving both main rumble motors AND progressive
/// `L2`/`R2` Adaptive Trigger effect blocks (`0x02` USB 48B / `0x31` Bluetooth 78B + CRC-32).
pub fn build_dualsense_haptics_report(
    left: u8,
    right: u8,
    left_trigger: u8,
    right_trigger: u8,
    bluetooth: bool,
    out: &mut [u8; 78],
) -> usize {
    out.fill(0);
    let mut r2_block = [0u8; 11];
    let mut l2_block = [0u8; 11];
    encode_dualsense_throttle_trigger(right_trigger, &mut r2_block);
    encode_dualsense_brake_trigger(left_trigger, &mut l2_block);

    if bluetooth {
        out[0] = 0x31;
        out[1] = 0x02;
        out[2] = 0x0F; // Compatible rumble + haptic emulation + R2 + L2 Adaptive Trigger flags.
        out[4] = right;
        out[5] = left;
        out[12..23].copy_from_slice(&r2_block);
        out[23..34].copy_from_slice(&l2_block);
        let crc = sony_bt_crc32(0xA2, &out[..74]);
        out[74..78].copy_from_slice(&crc.to_le_bytes());
        78
    } else {
        out[0] = 0x02;
        out[1] = 0x0F; // Compatible rumble + haptic emulation + R2 + L2 Adaptive Trigger flags.
        out[3] = right;
        out[4] = left;
        out[11..22].copy_from_slice(&r2_block);
        out[22..33].copy_from_slice(&l2_block);
        48
    }
}

/// Builds a `DualSense` (PS5) rumble-only HID output report into `out`, returning the packet length.
pub fn build_dualsense_rumble_report(
    left: u8,
    right: u8,
    bluetooth: bool,
    out: &mut [u8; 78],
) -> usize {
    out.fill(0);
    if bluetooth {
        out[0] = 0x31;
        out[1] = 0x02;
        out[2] = 0x03; // Compatible rumble + haptic emulation flags.
        out[4] = right;
        out[5] = left;
        let crc = sony_bt_crc32(0xA2, &out[..74]);
        out[74..78].copy_from_slice(&crc.to_le_bytes());
        78
    } else {
        out[0] = 0x02;
        out[1] = 0x03; // Compatible rumble + haptic emulation flags.
        out[3] = right;
        out[4] = left;
        48
    }
}

/// Builds a Windows Xbox HID 4-motor output report (report ID `0x03`, 9 bytes) driving both main
/// rumble motors and both Impulse Triggers (`LT` / `RT`).
pub fn build_xbox_hid_haptics_report(
    left: u8,
    right: u8,
    left_trigger: u8,
    right_trigger: u8,
    out: &mut [u8; 78],
) -> usize {
    out.fill(0);
    out[0] = 0x03; // Report ID
    out[1] = 0x0F; // Bitmask: LT (0x01) | RT (0x02) | Left Main (0x04) | Right Main (0x08).
    // Xbox HID scales all four motor magnitudes to 0..=100.
    out[2] = ((u16::from(left_trigger) * 100) / 255) as u8;
    out[3] = ((u16::from(right_trigger) * 100) / 255) as u8;
    out[4] = ((u16::from(left) * 100) / 255) as u8;
    out[5] = ((u16::from(right) * 100) / 255) as u8;
    out[6] = 0xFF; // Duration (continuous until updated)
    out[7] = 0x00; // Delay
    out[8] = 0xFF; // Repeat count
    9
}

/// Builds a standard Windows Xbox HID main-motor rumble output report (report ID `0x03`, 9 bytes).
pub fn build_xbox_hid_rumble_report(left: u8, right: u8, out: &mut [u8; 78]) -> usize {
    out.fill(0);
    out[0] = 0x03; // Report ID
    out[1] = 0x0C; // Left + Right main motors enabled.
    // Xbox HID scales motors 0..=100.
    out[4] = ((u16::from(left) * 100) / 255) as u8;
    out[5] = ((u16::from(right) * 100) / 255) as u8;
    out[6] = 0xFF; // Duration (continuous until updated)
    out[7] = 0x00; // Delay
    out[8] = 0xFF; // Repeat count
    9
}

/// Open native HID gamepad handle with inline scratch buffer for zero-alloc polling.
pub struct NativeHidPad {
    device: HidDevice,
    protocol: HidProtocol,
    path: String,
    product_name: String,
    vendor_id: u16,
    product_id: u16,
    last_input: RawGamepadInput,
    has_sample: bool,
    disconnected: bool,
    read_buf: [u8; 128],
}

impl NativeHidPad {
    /// Opens a specific HID gamepad by its device path and protocol.
    pub fn open(summary: &HidDeviceSummary) -> WinResult<Self> {
        let api = HidApi::new()?;
        let c_path = std::ffi::CString::new(summary.path.as_str())
            .map_err(|_| WinError::Invalid("HID path contains interior NUL byte".to_string()))?;
        let device = api.open_path(c_path.as_c_str())?;
        device.set_blocking_mode(false)?;

        Ok(Self {
            device,
            protocol: summary.protocol,
            path: summary.path.clone(),
            product_name: summary.product_name.clone(),
            vendor_id: summary.vendor_id,
            product_id: summary.product_id,
            last_input: RawGamepadInput::default(),
            has_sample: false,
            disconnected: false,
            read_buf: [0u8; 128],
        })
    }

    /// Opens the first supported physical HID gamepad found on the system.
    pub fn open_first() -> WinResult<Option<Self>> {
        let devices = enumerate_hid_gamepads()?;
        for summary in &devices {
            if let Ok(pad) = Self::open(summary) {
                return Ok(Some(pad));
            }
        }
        Ok(None)
    }

    /// Active HID wire protocol.
    #[inline]
    pub const fn protocol(&self) -> HidProtocol {
        self.protocol
    }

    /// Reports the haptic capability of this native HID controller.
    #[inline]
    pub const fn haptic_backend(&self) -> HapticBackend {
        match self.protocol {
            HidProtocol::DualSenseUsb | HidProtocol::DualSenseBt => {
                HapticBackend::DualSenseAdaptiveTriggers
            }
            HidProtocol::XboxHid => HapticBackend::XboxHidImpulseTriggers,
            HidProtocol::DualShock4Usb | HidProtocol::DualShock4Bt => HapticBackend::HidMainMotors,
        }
    }

    /// Device path string.
    #[inline]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Human-readable product name.
    #[inline]
    pub fn product_name(&self) -> &str {
        &self.product_name
    }

    /// USB Vendor ID and Product ID.
    #[inline]
    pub const fn vid_pid(&self) -> (u16, u16) {
        (self.vendor_id, self.product_id)
    }

    /// Returns `true` if the HID handle encountered an I/O disconnect error.
    #[inline]
    pub const fn is_disconnected(&self) -> bool {
        self.disconnected
    }

    /// Non-blocking drain-to-latest poll. Zero heap allocations.
    ///
    /// Drains all buffered HID reports so the control thread always sees the freshest sample.
    /// Returns `None` if the device returned a read error (disconnected) or no report has ever arrived.
    #[inline]
    pub fn poll(&mut self) -> Option<RawGamepadInput> {
        if self.disconnected {
            return None;
        }
        // Bound drain iterations per tick so a misbehaving device cannot starve the control loop.
        for _ in 0..32 {
            match self.device.read(&mut self.read_buf) {
                Ok(0) => break,
                Ok(n) => {
                    let slice = &self.read_buf[..n];
                    // Auto-refine USB vs BT protocol if report ID indicates Bluetooth extended mode.
                    if slice[0] == 0x11 && self.protocol == HidProtocol::DualShock4Usb {
                        self.protocol = HidProtocol::DualShock4Bt;
                    } else if slice[0] == 0x31 && self.protocol == HidProtocol::DualSenseUsb {
                        self.protocol = HidProtocol::DualSenseBt;
                    }

                    let decoded = match self.protocol {
                        HidProtocol::XboxHid => decode_xbox_hid_report(slice),
                        HidProtocol::DualShock4Usb | HidProtocol::DualShock4Bt => {
                            decode_ds4_report(slice)
                        }
                        HidProtocol::DualSenseUsb | HidProtocol::DualSenseBt => {
                            decode_dualsense_report(slice)
                        }
                    };
                    if let Some(sample) = decoded {
                        self.last_input = sample;
                        self.has_sample = true;
                    }
                }
                Err(_) => {
                    self.has_sample = false;
                    self.disconnected = true;
                    return None;
                }
            }
        }

        if self.has_sample {
            Some(self.last_input)
        } else {
            // Device is open and healthy, just hasn't pushed its first packet yet.
            Some(RawGamepadInput::default())
        }
    }

    /// Writes normalized `(left, right)` rumble intensities (`0.0..=1.0`) to the HID device.
    /// Zero heap allocations.
    #[inline]
    pub fn set_rumble(&mut self, left: f32, right: f32) -> WinResult<()> {
        self.set_haptics(left, right, 0.0, 0.0)
    }

    /// Writes normalized 4-channel haptics `(left, right, left_trigger, right_trigger)`
    /// (`0.0..=1.0`) to the HID device, driving `DualSense` Adaptive Triggers or Xbox HID
    /// Impulse Triggers when supported. Zero heap allocations.
    #[inline]
    pub fn set_haptics(
        &mut self,
        left: f32,
        right: f32,
        left_trigger: f32,
        right_trigger: f32,
    ) -> WinResult<()> {
        let to_u8 = |v: f32| -> u8 {
            if v.is_finite() {
                (v.clamp(0.0, 1.0) * 255.0).round() as u8
            } else {
                0
            }
        };
        let l = to_u8(left);
        let r = to_u8(right);
        let lt = to_u8(left_trigger);
        let rt = to_u8(right_trigger);

        let mut report = [0u8; 78];
        let len = match self.protocol {
            HidProtocol::XboxHid => build_xbox_hid_haptics_report(l, r, lt, rt, &mut report),
            HidProtocol::DualShock4Usb => build_ds4_rumble_report(l, r, false, &mut report),
            HidProtocol::DualShock4Bt => build_ds4_rumble_report(l, r, true, &mut report),
            HidProtocol::DualSenseUsb => {
                build_dualsense_haptics_report(l, r, lt, rt, false, &mut report)
            }
            HidProtocol::DualSenseBt => {
                build_dualsense_haptics_report(l, r, lt, rt, true, &mut report)
            }
        };

        self.device.write(&report[..len])?;
        Ok(())
    }
}

/// Enumerates connected native HID gamepads supported by `opplock-win`.
pub fn enumerate_hid_gamepads() -> WinResult<Vec<HidDeviceSummary>> {
    let api = HidApi::new()?;
    let mut out = Vec::new();
    for info in api.device_list() {
        if info.usage_page() != HID_USAGE_PAGE_GENERIC_DESKTOP
            || (info.usage() != HID_USAGE_GAMEPAD && info.usage() != HID_USAGE_JOYSTICK)
        {
            continue;
        }
        let is_bt = info.interface_number() == -1;
        let Some(protocol) = classify_hid_device(info.vendor_id(), info.product_id(), is_bt) else {
            continue;
        };
        let path = info.path().to_string_lossy().into_owned();
        let product_name = info.product_string().map_or_else(
            || format!("HID {:04X}:{:04X}", info.vendor_id(), info.product_id()),
            str::to_string,
        );
        out.push(HidDeviceSummary {
            path,
            product_name,
            vendor_id: info.vendor_id(),
            product_id: info.product_id(),
            protocol,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_conversions_center_and_invert_correctly() {
        assert_eq!(u8_axis_to_i16(128, false), 0);
        assert_eq!(u8_axis_to_i16(255, false), 32767);
        assert_eq!(u8_axis_to_i16(0, false), -32767);
        assert_eq!(u8_axis_to_i16(0, true), 32767);
        assert_eq!(u8_axis_to_i16(255, true), -32767);

        assert_eq!(u16_axis_to_i16(32768, false), 0);
        assert_eq!(u16_axis_to_i16(65535, false), 32767);
        assert_eq!(u16_axis_to_i16(0, false), -32767);
        assert_eq!(u16_axis_to_i16(0, true), 32767);
    }

    #[test]
    fn decode_ds4_usb_and_bt_reports() {
        let mut usb = [0u8; 64];
        usb[0] = 0x01;
        usb[1] = 255; // LX right
        usb[2] = 0; // LY up (inverted -> +32767)
        usb[3] = 128; // RX center
        usb[4] = 128; // RY center
        usb[5] = 0x20 | 0x02; // Cross (A) + Hat East (Right)
        usb[6] = 0x01 | 0x20; // L1 (LB) + Options (Start)
        usb[7] = 0x01; // PS (Guide)
        usb[8] = 180; // L2
        usb[9] = 240; // R2

        let parsed = decode_ds4_report(&usb).expect("decode DS4 USB");
        assert_eq!(parsed.thumb_lx, 32767);
        assert_eq!(parsed.thumb_ly, 32767);
        assert_eq!(parsed.left_trigger, 180);
        assert_eq!(parsed.right_trigger, 240);
        assert_eq!(
            parsed.buttons,
            XINPUT_A | XINPUT_DPAD_RIGHT | XINPUT_LB | XINPUT_START | XINPUT_GUIDE
        );

        let mut bt = [0u8; 78];
        bt[0] = 0x11;
        bt[3..12].copy_from_slice(&usb[1..10]);
        let parsed_bt = decode_ds4_report(&bt).expect("decode DS4 BT");
        assert_eq!(parsed_bt, parsed);
    }

    #[test]
    fn decode_dualsense_usb_and_bt_reports() {
        let mut usb = [0u8; 64];
        usb[0] = 0x01;
        usb[1] = 0; // LX left
        usb[2] = 255; // LY down (-32767)
        usb[3] = 128;
        usb[4] = 128;
        usb[5] = 77; // L2
        usb[6] = 255; // R2
        usb[8] = 0x40; // Circle (B) + Hat North (Up = 0)
        usb[9] = 0x02 | 0x10; // R1 (RB) + Create (Back)
        usb[10] = 0x00;

        let parsed = decode_dualsense_report(&usb).expect("decode DualSense USB");
        assert_eq!(parsed.thumb_lx, -32767);
        assert_eq!(parsed.thumb_ly, -32767);
        assert_eq!(parsed.left_trigger, 77);
        assert_eq!(parsed.right_trigger, 255);
        assert_eq!(
            parsed.buttons,
            XINPUT_B | XINPUT_DPAD_UP | XINPUT_RB | XINPUT_BACK
        );

        let mut bt = [0u8; 78];
        bt[0] = 0x31;
        bt[2..12].copy_from_slice(&usb[1..11]);
        let parsed_bt = decode_dualsense_report(&bt).expect("decode DualSense BT");
        assert_eq!(parsed_bt, parsed);
    }

    #[test]
    fn decode_xbox_hid_report_parses_axes_triggers_and_buttons() {
        let mut buf = [0u8; 16];
        buf[0] = 0x01;
        buf[1..3].copy_from_slice(&65535u16.to_le_bytes()); // LX right
        buf[3..5].copy_from_slice(&0u16.to_le_bytes()); // LY up (+32767)
        buf[5..7].copy_from_slice(&32768u16.to_le_bytes()); // RX center
        buf[7..9].copy_from_slice(&32768u16.to_le_bytes()); // RY center
        buf[9..11].copy_from_slice(&1023u16.to_le_bytes()); // LT max -> 255
        buf[11..13].copy_from_slice(&512u16.to_le_bytes()); // RT half -> 128
        buf[13] = 5; // 1-based hat South (Down)
        buf[14] = 0x01 | 0x40; // A + LB
        buf[15] = 0x08; // Start

        let parsed = decode_xbox_hid_report(&buf).expect("decode Xbox HID");
        assert_eq!(parsed.thumb_lx, 32767);
        assert_eq!(parsed.thumb_ly, 32767);
        assert_eq!(parsed.left_trigger, 255);
        assert_eq!(parsed.right_trigger, 128);
        assert_eq!(
            parsed.buttons,
            XINPUT_A | XINPUT_LB | XINPUT_START | XINPUT_DPAD_DOWN
        );
    }

    #[test]
    fn rumble_report_builders_set_ids_motors_and_crc() {
        let mut out = [0u8; 78];

        let len_ds4_usb = build_ds4_rumble_report(200, 100, false, &mut out);
        assert_eq!(len_ds4_usb, 32);
        assert_eq!(out[0], 0x05);
        assert_eq!(out[4], 100);
        assert_eq!(out[5], 200);

        let len_ds4_bt = build_ds4_rumble_report(200, 100, true, &mut out);
        assert_eq!(len_ds4_bt, 78);
        assert_eq!(out[0], 0x11);
        assert_eq!(out[6], 100);
        assert_eq!(out[7], 200);
        assert_ne!(&out[74..78], &[0, 0, 0, 0]);

        let len_dualsense_usb = build_dualsense_rumble_report(180, 90, false, &mut out);
        assert_eq!(len_dualsense_usb, 48);
        assert_eq!(out[0], 0x02);
        assert_eq!(out[3], 90);
        assert_eq!(out[4], 180);

        let len_dualsense_bt = build_dualsense_rumble_report(180, 90, true, &mut out);
        assert_eq!(len_dualsense_bt, 78);
        assert_eq!(out[0], 0x31);
        assert_eq!(out[4], 90);
        assert_eq!(out[5], 180);
        assert_ne!(&out[74..78], &[0, 0, 0, 0]);

        let len_xbox = build_xbox_hid_rumble_report(255, 128, &mut out);
        assert_eq!(len_xbox, 9);
        assert_eq!(out[0], 0x03);
        assert_eq!(out[1], 0x0C);
        assert_eq!(out[4], 100);
        assert_eq!(out[5], 50);
    }

    #[test]
    fn dualsense_adaptive_trigger_and_xbox_hid_4motor_report_layouts() {
        let mut out = [0u8; 78];

        // 1. DualSense USB (0x02, 48B) with active brake lockup (L2) and wheelspin (R2).
        let len_usb = build_dualsense_haptics_report(200, 100, 180, 220, false, &mut out);
        assert_eq!(len_usb, 48);
        assert_eq!(out[0], 0x02);
        assert_eq!(out[1], 0x0F); // Main motors + R2 + L2 valid flags
        assert_eq!(out[3], 100); // Right motor
        assert_eq!(out[4], 200); // Left motor
        // R2 block at 11..22
        assert_eq!(out[11], DUALSENSE_TRIGGER_MODE_VIBRATION);
        assert_eq!(out[12], 0x28);
        assert_eq!(out[13], 220);
        assert!((30..=50).contains(&out[14]));
        // L2 block at 22..33
        assert_eq!(out[22], DUALSENSE_TRIGGER_MODE_VIBRATION);
        assert_eq!(out[23], 0x20);
        assert_eq!(out[24], 180);
        assert!((22..=38).contains(&out[25]));

        // 2. DualSense USB with triggers off (0) emits OFF mode (0x05) on both triggers.
        let len_off = build_dualsense_haptics_report(0, 0, 0, 0, false, &mut out);
        assert_eq!(len_off, 48);
        assert_eq!(out[1], 0x0F);
        assert_eq!(out[11], DUALSENSE_TRIGGER_MODE_OFF);
        assert_eq!(out[22], DUALSENSE_TRIGGER_MODE_OFF);

        // 3. DualSense Bluetooth (0x31, 78B) shifts payload by +1 and appends IEEE 802.3 CRC-32.
        let len_bt = build_dualsense_haptics_report(160, 80, 255, 0, true, &mut out);
        assert_eq!(len_bt, 78);
        assert_eq!(out[0], 0x31);
        assert_eq!(out[1], 0x02);
        assert_eq!(out[2], 0x0F);
        assert_eq!(out[4], 80);
        assert_eq!(out[5], 160);
        // R2 off at 12..23
        assert_eq!(out[12], DUALSENSE_TRIGGER_MODE_OFF);
        // L2 active at 23..34
        assert_eq!(out[23], DUALSENSE_TRIGGER_MODE_VIBRATION);
        assert_eq!(out[25], 255);
        assert_eq!(out[26], 38);
        let expected_crc = sony_bt_crc32(0xA2, &out[..74]).to_le_bytes();
        assert_eq!(&out[74..78], &expected_crc);

        // 4. Xbox HID 4-motor report (0x03, 9B, flag 0x0F).
        let len_xbox4 = build_xbox_hid_haptics_report(255, 128, 255, 128, &mut out);
        assert_eq!(len_xbox4, 9);
        assert_eq!(out[0], 0x03);
        assert_eq!(out[1], 0x0F);
        assert_eq!(out[2], 100); // LT
        assert_eq!(out[3], 50); // RT
        assert_eq!(out[4], 100); // L main
        assert_eq!(out[5], 50); // R main
    }

    #[test]
    fn classify_hid_devices_matches_sony_and_xbox() {
        assert_eq!(
            classify_hid_device(VID_SONY, 0x09CC, false),
            Some(HidProtocol::DualShock4Usb)
        );
        assert_eq!(
            classify_hid_device(VID_SONY, 0x09CC, true),
            Some(HidProtocol::DualShock4Bt)
        );
        assert_eq!(
            classify_hid_device(VID_SONY, 0x0CE6, false),
            Some(HidProtocol::DualSenseUsb)
        );
        assert_eq!(
            classify_hid_device(VID_MICROSOFT, 0x0B12, false),
            Some(HidProtocol::XboxHid)
        );
        assert_eq!(classify_hid_device(0x1234, 0x5678, false), None);
    }
}
