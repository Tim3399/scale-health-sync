//! Merges the weight (2A9D) and body-composition (2A9C) packets of one weigh-in into a
//! single [`ScaleReading`] and derives the values Apple Health understands.

use crate::parse::{BodyCompositionPacket, ScaleDateTime, WeightPacket};

const KJ_PER_KCAL: f64 = 4.1868;

/// One complete weigh-in, in SI units. Body-composition fields are `None` when the scale
/// could not run an analysis (e.g. no bare-foot contact).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct ScaleReading {
    /// Stable key for de-duplication in HealthKit (`HKMetadataKeySyncIdentifier`).
    pub sync_id: String,
    /// Local time as reported by the scale; `None` if the scale clock was unset.
    pub timestamp: Option<ScaleDateTime>,
    /// UDS user slot on the scale.
    pub user_index: Option<u8>,
    /// Body weight in kg (always > 0).
    pub weight_kg: f64,
    /// BMI as computed by the scale.
    pub bmi: Option<f64>,
    /// Body fat in percent (0–100).
    pub body_fat_pct: Option<f64>,
    /// Muscle share in percent.
    pub muscle_pct: Option<f64>,
    /// Body water in percent of body weight.
    pub body_water_pct: Option<f64>,
    /// Lean body mass (weight minus fat mass) in kg.
    pub lean_body_mass_kg: Option<f64>,
    /// Bone mass in kg (lean mass minus soft lean mass).
    pub bone_mass_kg: Option<f64>,
    /// Basal metabolic rate in kcal/day (scale sends kJ).
    pub basal_metabolism_kcal: Option<f64>,
    /// Foot-to-foot impedance in ohm.
    pub impedance_ohm: Option<f64>,
}

impl ScaleReading {
    fn from_weight(w: &WeightPacket) -> Self {
        Self {
            sync_id: String::new(),
            timestamp: w.timestamp,
            user_index: w.user_index,
            weight_kg: w.weight_kg,
            bmi: w.bmi,
            body_fat_pct: None,
            muscle_pct: None,
            body_water_pct: None,
            lean_body_mass_kg: None,
            bone_mass_kg: None,
            basal_metabolism_kcal: None,
            impedance_ohm: None,
        }
    }

    fn apply_composition(&mut self, c: &BodyCompositionPacket) {
        if let Some(w) = c.weight_kg.filter(|w| *w > 0.0) {
            self.weight_kg = w;
        }
        if self.timestamp.is_none() {
            self.timestamp = c.timestamp;
        }
        if self.user_index.is_none() {
            self.user_index = c.user_index;
        }
        // Fat 0 means "no analysis" (BF500 history readings without foot contact).
        if c.body_fat_pct <= 0.0 {
            return;
        }
        let w = self.weight_kg;
        self.body_fat_pct = Some(c.body_fat_pct);
        self.muscle_pct = c.muscle_pct.filter(|v| *v > 0.0);
        self.impedance_ohm = c.impedance_ohm.filter(|v| *v > 0.0);
        self.basal_metabolism_kcal = c
            .basal_metabolism_kj
            .filter(|v| *v > 0)
            .map(|kj| round1(kj as f64 / KJ_PER_KCAL));
        if w > 0.0 {
            self.body_water_pct = c
                .body_water_mass_kg
                .filter(|v| *v > 0.0)
                .map(|m| round2(m / w * 100.0));
            let lbm = w * (1.0 - c.body_fat_pct / 100.0);
            self.lean_body_mass_kg = Some(round2(lbm));
            if let Some(soft_lean) = c.soft_lean_mass_kg.filter(|v| *v > 0.0) {
                self.bone_mass_kg = Some(round2(lbm - soft_lean));
            }
        }
    }

    fn finalize(mut self, device_tag: &str) -> Self {
        let ts = self
            .timestamp
            .map(|t| {
                format!(
                    "{:04}{:02}{:02}T{:02}{:02}{:02}",
                    t.year, t.month, t.day, t.hour, t.minute, t.second
                )
            })
            .unwrap_or_else(|| "notime".into());
        let user = self
            .user_index
            .map(|u| u.to_string())
            .unwrap_or_else(|| "x".into());
        self.sync_id = format!(
            "{device_tag}-u{user}-{ts}-{}g",
            (self.weight_kg * 1000.0).round() as i64
        );
        self
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Pairs weight and body-composition packets. The scale sends weight first, then
/// composition, for every reading (live and stored).
#[derive(Debug, Default)]
pub struct Assembler {
    device_tag: String,
    pending: Option<ScaleReading>,
}

impl Assembler {
    pub fn new(device_tag: impl Into<String>) -> Self {
        Self {
            device_tag: device_tag.into(),
            pending: None,
        }
    }

    /// Returns a finished measurement if a previous, unpaired weight had to be flushed.
    /// An unsuccessful weight (0xFFFF) flushes but starts no new reading, so the body
    /// composition packet that follows it is dropped as well.
    pub fn on_weight(&mut self, w: &WeightPacket) -> Option<ScaleReading> {
        let flushed = self.flush();
        if !w.unsuccessful && w.weight_kg > 0.0 {
            self.pending = Some(ScaleReading::from_weight(w));
        }
        flushed
    }

    /// Returns the completed measurement. A composition packet without a preceding
    /// weight packet is only published if it carries its own weight.
    pub fn on_composition(&mut self, c: &BodyCompositionPacket) -> Vec<ScaleReading> {
        let mut out = Vec::new();
        let mut m = match self.pending.take() {
            Some(p) if same_reading(&p, c) => p,
            Some(p) => {
                out.push(p.finalize(&self.device_tag));
                match composition_only(c) {
                    Some(m) => m,
                    None => return out,
                }
            }
            None => match composition_only(c) {
                Some(m) => m,
                None => return out,
            },
        };
        m.apply_composition(c);
        out.push(m.finalize(&self.device_tag));
        out
    }

    /// Publish whatever is still pending (disconnect / idle timeout).
    pub fn flush(&mut self) -> Option<ScaleReading> {
        self.pending.take().map(|m| m.finalize(&self.device_tag))
    }
}

fn same_reading(p: &ScaleReading, c: &BodyCompositionPacket) -> bool {
    let user_ok = match (p.user_index, c.user_index) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };
    let time_ok = match (p.timestamp, c.timestamp) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };
    user_ok && time_ok
}

fn composition_only(c: &BodyCompositionPacket) -> Option<ScaleReading> {
    let w = c.weight_kg.filter(|w| *w > 0.0)?;
    Some(ScaleReading::from_weight(&WeightPacket {
        weight_kg: w,
        timestamp: c.timestamp,
        user_index: c.user_index,
        unsuccessful: false,
        bmi: None,
        height_m: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{hex, parse_body_composition, parse_weight};

    fn close(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() < 0.02)
    }

    #[test]
    fn bf500_full_weigh_in() {
        // Expected values from openScale's test capture #1034.
        let mut a = Assembler::new("bf500");
        assert!(
            a.on_weight(
                &parse_weight(&hex("0E A8 3E E9 07 08 18 0B 10 33 01 EA 00 3A 07")).unwrap()
            )
            .is_none()
        );
        let out = a.on_composition(
            &parse_body_composition(&hex("98 03 AD 00 53 1D 9D 01 24 31 6C 25 F8 20")).unwrap(),
        );
        assert_eq!(out.len(), 1);
        let m = &out[0];
        assert!((m.weight_kg - 80.2).abs() < 0.01);
        assert!(close(m.body_fat_pct, 17.3));
        assert!(close(m.muscle_pct, 41.3));
        assert!(close(m.body_water_pct, 59.73));
        assert!(close(m.lean_body_mass_kg, 66.33));
        assert!(close(m.bone_mass_kg, 3.43));
        assert!(close(m.impedance_ohm, 844.0));
        assert!(close(m.basal_metabolism_kcal, 1793.0));
        assert!(close(m.bmi, 23.4));
        assert_eq!(m.sync_id, "bf500-u1-20250824T111651-80200g");
        assert!(a.flush().is_none());
    }

    #[test]
    fn bf500_history_reading_without_analysis() {
        // Stored reading delivered during consent, no foot contact (openScale #1553).
        let mut a = Assembler::new("bf500");
        a.on_weight(&parse_weight(&hex("0E EC 36 EA 07 0A 11 0F 0A 1C 01 EB 00 C2 06")).unwrap());
        let out = a.on_composition(
            &parse_body_composition(&hex("98 03 00 00 CE 1A 00 00 00 00 00 00 00 00")).unwrap(),
        );
        let m = &out[0];
        assert!((m.weight_kg - 70.3).abs() < 0.01);
        assert_eq!(m.body_fat_pct, None);
        assert_eq!(m.lean_body_mass_kg, None);
        assert_eq!(m.basal_metabolism_kcal, None);
    }

    #[test]
    fn unpaired_weight_is_flushed_on_next_weight() {
        let mut a = Assembler::new("bf500");
        let w1 = parse_weight(&hex("0E A6 48 E9 07 08 1D 0A 03 16 01 3A 01 B8 06")).unwrap();
        let w2 = parse_weight(&hex("0E A2 48 E9 07 08 1D 0A 04 15 01 3A 01 B8 06")).unwrap();
        assert!(a.on_weight(&w1).is_none());
        let flushed = a.on_weight(&w2).unwrap();
        assert!((flushed.weight_kg - 92.99).abs() < 0.01);
        assert!(flushed.body_fat_pct.is_none());
        assert!((a.flush().unwrap().weight_kg - 92.97).abs() < 0.01);
    }
    const W1: &str = "0E A8 3E E9 07 08 18 0B 10 33 01 EA 00 3A 07";
    const C1: &str = "98 03 AD 00 53 1D 9D 01 24 31 6C 25 F8 20";
    const W2: &str = "0E EC 36 EA 07 0A 11 0F 0A 1C 01 EB 00 C2 06";
    const C2: &str = "98 03 00 00 CE 1A 00 00 00 00 00 00 00 00";

    fn feed(a: &mut Assembler, packets: &[(&str, bool)]) -> Vec<ScaleReading> {
        let mut out = Vec::new();
        for (p, is_weight) in packets {
            if *is_weight {
                out.extend(a.on_weight(&parse_weight(&hex(p)).unwrap()));
            } else {
                out.extend(a.on_composition(&parse_body_composition(&hex(p)).unwrap()));
            }
        }
        out.extend(a.flush());
        out
    }

    #[test]
    fn several_stored_readings_in_a_row() {
        let mut a = Assembler::new("bf500");
        let out = feed(&mut a, &[(W1, true), (C1, false), (W2, true), (C2, false)]);
        assert_eq!(out.len(), 2);
        assert!((out[0].weight_kg - 80.2).abs() < 0.01);
        assert!((out[1].weight_kg - 70.3).abs() < 0.01);
        assert_ne!(out[0].sync_id, out[1].sync_id);
    }

    #[test]
    fn replayed_history_gives_identical_sync_ids() {
        // The BF 500 re-sends stored readings; Health de-duplicates on sync_id.
        let first = feed(&mut Assembler::new("bf500"), &[(W1, true), (C1, false)]);
        let again = feed(&mut Assembler::new("bf500"), &[(W1, true), (C1, false)]);
        assert_eq!(first, again);
    }

    #[test]
    fn unsuccessful_weight_and_its_composition_are_dropped() {
        let mut a = Assembler::new("bf500");
        let out = feed(&mut a, &[("00 FF FF", true), (C1, false)]);
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn unsuccessful_weight_still_flushes_previous_reading() {
        let mut a = Assembler::new("bf500");
        let out = feed(&mut a, &[(W2, true), ("00 FF FF", true)]);
        assert_eq!(out.len(), 1);
        assert!((out[0].weight_kg - 70.3).abs() < 0.01);
    }

    #[test]
    fn composition_for_other_user_does_not_merge() {
        // Weight from user 1, composition from user 2 (flags 0x0004 = user present).
        let mut a = Assembler::new("bf500");
        a.on_weight(&parse_weight(&hex(W1)).unwrap());
        let out = a.on_composition(&parse_body_composition(&hex("04 00 AD 00 02")).unwrap());
        assert_eq!(out.len(), 1, "only the flushed weight");
        assert_eq!(out[0].user_index, Some(1));
        assert_eq!(out[0].body_fat_pct, None);
    }

    #[test]
    fn composition_with_different_timestamp_does_not_merge() {
        let mut a = Assembler::new("bf500");
        a.on_weight(&parse_weight(&hex(W1)).unwrap());
        // flags 0x0002 (time) | 0x0400 (weight); other day, own weight 70 kg
        let out = a.on_composition(
            &parse_body_composition(&hex("02 04 C8 00 E9 07 08 19 0B 10 33 B0 36")).unwrap(),
        );
        assert_eq!(out.len(), 2);
        assert!((out[0].weight_kg - 80.2).abs() < 0.01);
        assert!((out[1].weight_kg - 70.0).abs() < 0.01);
        assert!(close(out[1].body_fat_pct, 20.0));
    }

    #[test]
    fn composition_without_weight_and_without_pending_is_dropped() {
        let mut a = Assembler::new("bf500");
        assert!(
            a.on_composition(&parse_body_composition(&hex(C1)).unwrap())
                .is_empty()
        );
    }

    #[test]
    fn reading_without_timestamp_gets_notime_sync_id() {
        let mut a = Assembler::new("bf500");
        a.on_weight(&parse_weight(&[0x00, 0xA4, 0x38]).unwrap());
        let m = a.flush().unwrap();
        assert_eq!(m.sync_id, "bf500-ux-notime-72500g");
        assert_eq!(m.timestamp, None);
    }

    #[test]
    fn fat_without_soft_lean_gives_lbm_but_no_bone() {
        let mut a = Assembler::new("bf500");
        a.on_weight(&parse_weight(&[0x00, 0xA0, 0x0F]).unwrap()); // 20 kg
        // flags 0x0400 weight present: 25.0 % fat, weight 80 kg overrides
        let out = a.on_composition(&parse_body_composition(&hex("00 04 FA 00 80 3E")).unwrap());
        let m = &out[0];
        assert!((m.weight_kg - 80.0).abs() < 0.01);
        assert!(close(m.lean_body_mass_kg, 60.0));
        assert_eq!(m.bone_mass_kg, None);
        assert_eq!(m.body_water_pct, None);
    }
}
