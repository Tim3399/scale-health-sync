//! Byte payloads the app writes to the scale.

use crate::parse::{ScaleDateTime, UCP_OP_CONSENT, UCP_OP_REGISTER_NEW_USER};

/// Current Time (0x2A2B): Date Time + day of week (1 = Monday … 7 = Sunday) +
/// fractions256 + adjust reason.
pub fn current_time(now: ScaleDateTime, day_of_week: u8) -> Vec<u8> {
    let y = now.year.to_le_bytes();
    vec![
        y[0],
        y[1],
        now.month,
        now.day,
        now.hour,
        now.minute,
        now.second,
        day_of_week,
        0,
        0,
    ]
}

/// UDS Control Point: register a new user protected by a 4-digit consent code.
pub fn register_new_user(consent_code: u16) -> Vec<u8> {
    let c = consent_code.to_le_bytes();
    vec![UCP_OP_REGISTER_NEW_USER, c[0], c[1]]
}

/// UDS Control Point: authorize as an existing user slot.
pub fn consent(user_index: u8, consent_code: u16) -> Vec<u8> {
    let c = consent_code.to_le_bytes();
    vec![UCP_OP_CONSENT, user_index, c[0], c[1]]
}

pub fn date_of_birth(year: u16, month: u8, day: u8) -> Vec<u8> {
    let y = year.to_le_bytes();
    vec![y[0], y[1], month, day]
}

/// UDS Gender: 0 = male, 1 = female.
pub fn gender(female: bool) -> Vec<u8> {
    vec![u8::from(female)]
}

/// UDS Height in cm (uint16 LE).
pub fn height_cm(cm: u16) -> Vec<u8> {
    cm.min(300).to_le_bytes().to_vec()
}

/// UDS Database Change Increment (uint32 LE).
pub fn change_increment(value: u32) -> Vec<u8> {
    value.to_le_bytes().to_vec()
}

/// Beurer activity level 1 (low) … 5 (very high).
pub fn activity_level(level: u8) -> Vec<u8> {
    vec![level.clamp(1, 5)]
}

/// Beurer "take measurement" trigger (write 0x00 to 0xFFF4).
pub fn take_measurement() -> Vec<u8> {
    vec![0x00]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payloads() {
        assert_eq!(register_new_user(1234), vec![0x01, 0xD2, 0x04]);
        assert_eq!(consent(1, 1234), vec![0x02, 0x01, 0xD2, 0x04]);
        assert_eq!(date_of_birth(1990, 5, 17), vec![0xC6, 0x07, 5, 17]);
        assert_eq!(height_cm(185), vec![185, 0]);
        assert_eq!(change_increment(1), vec![1, 0, 0, 0]);
        assert_eq!(activity_level(9), vec![5]);
        let now = ScaleDateTime {
            year: 2026,
            month: 12,
            day: 7,
            hour: 17,
            minute: 5,
            second: 9,
        };
        assert_eq!(
            current_time(now, 1),
            vec![0xEA, 0x07, 12, 7, 17, 5, 9, 1, 0, 0]
        );
    }
}
