//! Decoders for the standard Weight Scale / Body Composition / User Data packets.
//!
//! Field layout and scaling follow the Bluetooth SIG characteristic definitions, as
//! implemented in openScale's `StandardWeightProfileHandler.kt`.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    TooShort { needed: usize, got: usize },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::TooShort { needed, got } => {
                write!(f, "packet too short: needed {needed} bytes, got {got}")
            }
        }
    }
}

impl std::error::Error for ParseError {}

/// Bluetooth "Date Time" (2A08 layout), as sent by the scale in local time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct ScaleDateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl ScaleDateTime {
    /// Year, month or day 0 means "unknown"; impossible values are rejected too.
    fn checked(self) -> Option<Self> {
        let valid = self.year != 0
            && (1..=12).contains(&self.month)
            && (1..=days_in_month(self.year, self.month)).contains(&self.day)
            && self.hour < 24
            && self.minute < 60
            && self.second < 60;
        valid.then_some(self)
    }
}

fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400) => {
            29
        }
        2 => 28,
        _ => 0,
    }
}

/// Raw value the Weight Scale / Body Composition specs reserve for "Measurement
/// Unsuccessful" in the weight and body-fat fields.
pub const MEASUREMENT_UNSUCCESSFUL: u16 = 0xFFFF;

/// Decoded Weight Measurement (0x2A9D).
#[derive(Debug, Clone, PartialEq)]
pub struct WeightPacket {
    /// Weight in kg; 0.0 when [`Self::unsuccessful`] is set.
    pub weight_kg: f64,
    /// The scale reported "Measurement Unsuccessful" (raw weight 0xFFFF).
    pub unsuccessful: bool,
    /// Time stamp from the scale (local time), if present and valid.
    pub timestamp: Option<ScaleDateTime>,
    /// UDS user slot the reading belongs to.
    pub user_index: Option<u8>,
    /// BMI as computed by the scale.
    pub bmi: Option<f64>,
    /// Height in metres as stored on the scale.
    pub height_m: Option<f64>,
}

/// Decoded Body Composition Measurement (0x2A9C). Masses are in kg.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BodyCompositionPacket {
    pub body_fat_pct: f64,
    pub timestamp: Option<ScaleDateTime>,
    pub user_index: Option<u8>,
    pub basal_metabolism_kj: Option<u16>,
    pub muscle_pct: Option<f64>,
    pub muscle_mass_kg: Option<f64>,
    pub fat_free_mass_kg: Option<f64>,
    pub soft_lean_mass_kg: Option<f64>,
    pub body_water_mass_kg: Option<f64>,
    pub impedance_ohm: Option<f64>,
    pub weight_kg: Option<f64>,
    pub height_raw: Option<u16>,
    pub multi_packet: bool,
}

/// User Control Point (0x2A9F) response indication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UcpResponse {
    pub request_opcode: u8,
    pub result: UcpResult,
    /// For a successful "register new user": the index the scale assigned.
    pub user_index: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum UcpResult {
    Success,
    OpCodeNotSupported,
    InvalidParameter,
    OperationFailed,
    UserNotAuthorized,
    Other { code: u8 },
}

impl From<u8> for UcpResult {
    fn from(code: u8) -> Self {
        match code {
            0x01 => UcpResult::Success,
            0x02 => UcpResult::OpCodeNotSupported,
            0x03 => UcpResult::InvalidParameter,
            0x04 => UcpResult::OperationFailed,
            0x05 => UcpResult::UserNotAuthorized,
            code => UcpResult::Other { code },
        }
    }
}

pub const UCP_OP_REGISTER_NEW_USER: u8 = 0x01;
pub const UCP_OP_CONSENT: u8 = 0x02;
pub const UCP_OP_RESPONSE: u8 = 0x20;

const LB_TO_KG: f64 = 0.453_592_37;

struct Reader<'a> {
    b: &'a [u8],
    off: usize,
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, off: 0 }
    }
    fn need(&self, n: usize) -> Result<(), ParseError> {
        if self.off + n > self.b.len() {
            Err(ParseError::TooShort {
                needed: self.off + n,
                got: self.b.len(),
            })
        } else {
            Ok(())
        }
    }
    fn u8(&mut self) -> Result<u8, ParseError> {
        self.need(1)?;
        let v = self.b[self.off];
        self.off += 1;
        Ok(v)
    }
    fn u16(&mut self) -> Result<u16, ParseError> {
        self.need(2)?;
        let v = u16::from_le_bytes([self.b[self.off], self.b[self.off + 1]]);
        self.off += 2;
        Ok(v)
    }
    fn date_time(&mut self) -> Result<Option<ScaleDateTime>, ParseError> {
        let dt = ScaleDateTime {
            year: self.u16()?,
            month: self.u8()?,
            day: self.u8()?,
            hour: self.u8()?,
            minute: self.u8()?,
            second: self.u8()?,
        };
        Ok(dt.checked())
    }
}

/// Standard mass field: 0.005 kg resolution, or 0.01 lb when the imperial flag is set.
fn mass_kg(raw: u16, imperial: bool) -> f64 {
    if imperial {
        raw as f64 * 0.01 * LB_TO_KG
    } else {
        raw as f64 * 0.005
    }
}

pub fn parse_weight(data: &[u8]) -> Result<WeightPacket, ParseError> {
    let mut r = Reader::new(data);
    let flags = r.u8()?;
    let imperial = flags & 0x01 != 0;
    let raw = r.u16()?;
    let unsuccessful = raw == MEASUREMENT_UNSUCCESSFUL;
    let weight_kg = if unsuccessful {
        0.0
    } else {
        mass_kg(raw, imperial)
    };
    let timestamp = if flags & 0x02 != 0 {
        r.date_time()?
    } else {
        None
    };
    let user_index = if flags & 0x04 != 0 {
        Some(r.u8()?)
    } else {
        None
    };
    let (bmi, height_m) = if flags & 0x08 != 0 {
        let bmi = r.u16()? as f64 * 0.1;
        let h = r.u16()?;
        // 0.001 m in SI, 0.1 inch in imperial.
        let height = if imperial {
            h as f64 * 0.1 * 0.0254
        } else {
            h as f64 * 0.001
        };
        (Some(bmi), Some(height))
    } else {
        (None, None)
    };
    Ok(WeightPacket {
        weight_kg,
        unsuccessful,
        timestamp,
        user_index,
        bmi,
        height_m,
    })
}

pub fn parse_body_composition(data: &[u8]) -> Result<BodyCompositionPacket, ParseError> {
    let mut r = Reader::new(data);
    let flags = r.u16()?;
    let imperial = flags & 0x0001 != 0;
    let mut p = BodyCompositionPacket {
        body_fat_pct: match r.u16()? {
            // "Measurement Unsuccessful": treat like "no analysis".
            MEASUREMENT_UNSUCCESSFUL => 0.0,
            raw => raw as f64 * 0.1,
        },
        ..Default::default()
    };
    let mass = |r: &mut Reader| r.u16().map(|v| mass_kg(v, imperial));

    if flags & 0x0002 != 0 {
        p.timestamp = r.date_time()?;
    }
    if flags & 0x0004 != 0 {
        p.user_index = Some(r.u8()?);
    }
    if flags & 0x0008 != 0 {
        p.basal_metabolism_kj = Some(r.u16()?);
    }
    if flags & 0x0010 != 0 {
        p.muscle_pct = Some(r.u16()? as f64 * 0.1);
    }
    if flags & 0x0020 != 0 {
        p.muscle_mass_kg = Some(mass(&mut r)?);
    }
    if flags & 0x0040 != 0 {
        p.fat_free_mass_kg = Some(mass(&mut r)?);
    }
    if flags & 0x0080 != 0 {
        p.soft_lean_mass_kg = Some(mass(&mut r)?);
    }
    if flags & 0x0100 != 0 {
        p.body_water_mass_kg = Some(mass(&mut r)?);
    }
    if flags & 0x0200 != 0 {
        p.impedance_ohm = Some(r.u16()? as f64 * 0.1);
    }
    if flags & 0x0400 != 0 {
        p.weight_kg = Some(mass(&mut r)?);
    }
    if flags & 0x0800 != 0 {
        p.height_raw = Some(r.u16()?);
    }
    p.multi_packet = flags & 0x1000 != 0;
    Ok(p)
}

/// Returns `None` for indications that are not a response (opcode != 0x20).
pub fn parse_ucp_response(data: &[u8]) -> Result<Option<UcpResponse>, ParseError> {
    let mut r = Reader::new(data);
    if r.u8()? != UCP_OP_RESPONSE {
        return Ok(None);
    }
    let request_opcode = r.u8()?;
    let result = UcpResult::from(r.u8()?);
    // Present only on a successful registration. A scale that omits it is handled by the
    // session (registration cannot complete without a slot index).
    let user_index = if request_opcode == UCP_OP_REGISTER_NEW_USER && result == UcpResult::Success {
        data.get(3).copied()
    } else {
        None
    };
    Ok(Some(UcpResponse {
        request_opcode,
        result,
        user_index,
    }))
}

#[cfg(test)]
pub(crate) fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    // Real BF500 weigh-in, openScale StandardWeightProfileHandlerTest (#1034).
    const BF500_WEIGHT: &str = "0E A8 3E E9 07 08 18 0B 10 33 01 EA 00 3A 07";
    const BF500_COMP: &str = "98 03 AD 00 53 1D 9D 01 24 31 6C 25 F8 20";

    #[test]
    fn weight_bf500() {
        let w = parse_weight(&hex(BF500_WEIGHT)).unwrap();
        assert!(close(w.weight_kg, 80.2));
        assert_eq!(
            w.timestamp,
            Some(ScaleDateTime {
                year: 2025,
                month: 8,
                day: 24,
                hour: 11,
                minute: 16,
                second: 51
            })
        );
        assert_eq!(w.user_index, Some(1));
        assert!(close(w.bmi.unwrap(), 23.4));
        assert!(close(w.height_m.unwrap(), 1.85));
    }

    #[test]
    fn body_comp_bf500() {
        let c = parse_body_composition(&hex(BF500_COMP)).unwrap();
        assert!(close(c.body_fat_pct, 17.3));
        assert_eq!(c.basal_metabolism_kj, Some(7507));
        assert!(close(c.muscle_pct.unwrap(), 41.3));
        assert!(close(c.soft_lean_mass_kg.unwrap(), 62.9));
        assert!(close(c.body_water_mass_kg.unwrap(), 47.9));
        assert!(close(c.impedance_ohm.unwrap(), 844.0));
        assert_eq!(c.weight_kg, None);
        assert!(!c.multi_packet);
    }

    #[test]
    fn weight_minimal_kg() {
        // flags 0x00, 72.5 kg / 0.005 = 14500 = 0x38A4
        let w = parse_weight(&[0x00, 0xA4, 0x38]).unwrap();
        assert!(close(w.weight_kg, 72.5));
        assert_eq!(w.timestamp, None);
    }

    #[test]
    fn weight_imperial() {
        // 160.00 lb = 16000 = 0x3E80
        let w = parse_weight(&[0x01, 0x80, 0x3E]).unwrap();
        assert!(close(w.weight_kg, 72.57));
    }

    #[test]
    fn invalid_timestamp_is_none() {
        let w = parse_weight(&hex("06 EC 36 00 00 00 00 00 00 00 01")).unwrap();
        assert_eq!(w.timestamp, None);
        let w = parse_weight(&hex("06 EC 36 EA 07 02 1E 00 00 00 01")).unwrap(); // 30 Feb
        assert_eq!(w.timestamp, None);
    }

    #[test]
    fn truncated_packets_error() {
        assert!(parse_weight(&[0x0E, 0xA8]).is_err());
        assert!(parse_body_composition(&hex("98 03 AD 00 53")).is_err());
    }

    #[test]
    fn ucp_responses() {
        let r = parse_ucp_response(&[0x20, 0x01, 0x01, 0x03])
            .unwrap()
            .unwrap();
        assert_eq!(r.result, UcpResult::Success);
        assert_eq!(r.user_index, Some(3));
        let r = parse_ucp_response(&[0x20, 0x02, 0x01]).unwrap().unwrap();
        assert_eq!(
            (r.request_opcode, r.result),
            (UCP_OP_CONSENT, UcpResult::Success)
        );
        let r = parse_ucp_response(&[0x20, 0x02, 0x05]).unwrap().unwrap();
        assert_eq!(r.result, UcpResult::UserNotAuthorized);
        assert_eq!(parse_ucp_response(&[0x01, 0x02]).unwrap(), None);
    }
    #[test]
    fn weight_measurement_unsuccessful() {
        // Weight 0xFFFF = "Measurement Unsuccessful"; must not become 327.675 kg.
        let w = parse_weight(&[0x00, 0xFF, 0xFF]).unwrap();
        assert!(w.unsuccessful);
        assert_eq!(w.weight_kg, 0.0);
        let w = parse_weight(&[0x00, 0xFE, 0xFF]).unwrap();
        assert!(!w.unsuccessful);
        assert!(close(w.weight_kg, 327.67));
    }

    #[test]
    fn body_fat_measurement_unsuccessful_means_no_analysis() {
        let c = parse_body_composition(&[0x00, 0x00, 0xFF, 0xFF]).unwrap();
        assert_eq!(c.body_fat_pct, 0.0);
    }

    #[test]
    fn body_comp_imperial_masses_and_own_weight() {
        // flags: imperial(0x0001) | soft lean(0x0080) | water(0x0100) | weight(0x0400)
        // fat 20.0 %, soft lean 120.00 lb, water 90.00 lb, weight 176.00 lb
        let c =
            parse_body_composition(&[0x81, 0x05, 0xC8, 0x00, 0xE0, 0x2E, 0x28, 0x23, 0xC0, 0x44])
                .unwrap();
        assert!(close(c.body_fat_pct, 20.0));
        assert!(close(c.soft_lean_mass_kg.unwrap(), 54.43));
        assert!(close(c.body_water_mass_kg.unwrap(), 40.82));
        assert!(close(c.weight_kg.unwrap(), 79.83));
    }

    #[test]
    fn body_comp_all_optional_fields() {
        // Every flag bit 0x0002..0x0800 set; fields in spec order.
        let mut d = vec![0xFE, 0x1F, 0xAD, 0x00]; // flags incl. multi-packet, fat 17.3
        d.extend([0xEA, 0x07, 12, 8, 7, 30, 0]); // 2026-12-08 07:30:00
        d.push(3); // user
        d.extend(7507u16.to_le_bytes()); // BMR kJ
        d.extend(413u16.to_le_bytes()); // muscle 41.3 %
        d.extend(6000u16.to_le_bytes()); // muscle mass 30 kg
        d.extend(13266u16.to_le_bytes()); // fat-free 66.33 kg
        d.extend(12580u16.to_le_bytes()); // soft lean 62.9 kg
        d.extend(9580u16.to_le_bytes()); // water 47.9 kg
        d.extend(8440u16.to_le_bytes()); // impedance 844.0
        d.extend(16040u16.to_le_bytes()); // weight 80.2 kg
        d.extend(1850u16.to_le_bytes()); // height raw
        let c = parse_body_composition(&d).unwrap();
        assert_eq!(c.user_index, Some(3));
        assert_eq!(c.timestamp.unwrap().day, 8);
        assert!(close(c.muscle_mass_kg.unwrap(), 30.0));
        assert!(close(c.fat_free_mass_kg.unwrap(), 66.33));
        assert!(close(c.weight_kg.unwrap(), 80.2));
        assert_eq!(c.height_raw, Some(1850));
        assert!(c.multi_packet);
    }

    #[test]
    fn calendar_edge_cases() {
        let ts = |y: u16, m: u8, d: u8, h: u8| {
            let y = y.to_le_bytes();
            parse_weight(&[0x02, 0xA4, 0x38, y[0], y[1], m, d, h, 0, 0])
                .unwrap()
                .timestamp
        };
        assert!(ts(2024, 2, 29, 12).is_some(), "leap day");
        assert!(ts(2025, 2, 29, 12).is_none(), "no leap day");
        assert!(ts(2000, 2, 29, 12).is_some(), "400-year rule");
        assert!(ts(2100, 2, 29, 12).is_none(), "100-year rule");
        assert!(ts(2026, 4, 31, 12).is_none());
        assert!(ts(2026, 13, 1, 12).is_none());
        assert!(ts(2026, 12, 31, 23).is_some());
        assert!(ts(2026, 12, 31, 24).is_none());
    }

    /// No input may panic: every prefix of real packets and some junk is either parsed
    /// or rejected with an error.
    #[test]
    fn never_panics_on_truncated_or_junk_input() {
        let samples = [
            hex(BF500_WEIGHT),
            hex(BF500_COMP),
            vec![0xFF; 40],
            vec![0x00; 40],
            vec![0x20, 0x01, 0x01, 0x07],
        ];
        for s in &samples {
            for n in 0..=s.len() {
                let _ = parse_weight(&s[..n]);
                let _ = parse_body_composition(&s[..n]);
                let _ = parse_ucp_response(&s[..n]);
            }
        }
        assert!(parse_weight(&[]).is_err());
        assert!(parse_body_composition(&[0x00]).is_err());
        assert!(parse_ucp_response(&[]).is_err());
        assert!(parse_ucp_response(&[0x20, 0x02]).is_err());
    }

    #[test]
    fn register_success_without_index_parses_as_none() {
        let r = parse_ucp_response(&[0x20, 0x01, 0x01]).unwrap().unwrap();
        assert_eq!(r.result, UcpResult::Success);
        assert_eq!(r.user_index, None);
    }

    #[test]
    fn ucp_unknown_result_code() {
        let r = parse_ucp_response(&[0x20, 0x02, 0x42]).unwrap().unwrap();
        assert_eq!(r.result, UcpResult::Other { code: 0x42 });
    }
}
