//! GATT services and characteristics used by the supported scales.
//!
//! All values are 16-bit Bluetooth UUIDs. Standard ones come from the Bluetooth SIG
//! assigned numbers; the Beurer vendor ones follow openScale's
//! `StandardBeurerSanitasHandler.kt`.

/// A 16-bit Bluetooth UUID.
pub type Uuid16 = u16;

// ---- Standard services ------------------------------------------------------
pub const SVC_CURRENT_TIME: Uuid16 = 0x1805;
pub const SVC_DEVICE_INFO: Uuid16 = 0x180A;
pub const SVC_BATTERY: Uuid16 = 0x180F;
pub const SVC_BODY_COMPOSITION: Uuid16 = 0x181B;
pub const SVC_USER_DATA: Uuid16 = 0x181C;
pub const SVC_WEIGHT_SCALE: Uuid16 = 0x181D;

// ---- Standard characteristics -----------------------------------------------
pub const CHR_BATTERY_LEVEL: Uuid16 = 0x2A19;
pub const CHR_MODEL_NUMBER: Uuid16 = 0x2A24;
pub const CHR_MANUFACTURER_NAME: Uuid16 = 0x2A29;
pub const CHR_CURRENT_TIME: Uuid16 = 0x2A2B;
pub const CHR_USER_DATE_OF_BIRTH: Uuid16 = 0x2A85;
pub const CHR_USER_GENDER: Uuid16 = 0x2A8C;
pub const CHR_USER_HEIGHT: Uuid16 = 0x2A8E;
pub const CHR_DATABASE_CHANGE_INCREMENT: Uuid16 = 0x2A99;
pub const CHR_BODY_COMPOSITION_MEASUREMENT: Uuid16 = 0x2A9C;
pub const CHR_WEIGHT_MEASUREMENT: Uuid16 = 0x2A9D;
pub const CHR_USER_CONTROL_POINT: Uuid16 = 0x2A9F;

// ---- Beurer BF 500 vendor service -------------------------------------------
pub const SVC_BEURER_BF500: Uuid16 = 0xFFFF;
pub const CHR_BF500_USER_LIST: Uuid16 = 0xFFF1;
pub const CHR_BF500_ACTIVITY: Uuid16 = 0xFFF2;
pub const CHR_BF500_TAKE_MEASUREMENT: Uuid16 = 0xFFF4;

/// Full 128-bit string form (`0000xxxx-0000-1000-8000-00805f9b34fb`), as CoreBluetooth
/// and most BLE stacks print it.
pub fn uuid_string(u: Uuid16) -> String {
    format!("0000{u:04x}-0000-1000-8000-00805f9b34fb")
}
