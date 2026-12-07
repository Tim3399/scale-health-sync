//! UniFFI surface for Swift. Thin, thread-safe wrapper around [`Bf500Session`].

use std::sync::Mutex;

use crate::ScaleDateTime;
use crate::gatt;
use crate::session::{Action, Bf500Session, ScaleLink, SessionState, UserProfile};

#[derive(uniffi::Object)]
pub struct ScaleSession {
    inner: Mutex<Bf500Session>,
}

#[uniffi::export]
impl ScaleSession {
    #[uniffi::constructor]
    pub fn new_bf500(profile: UserProfile, link: Option<ScaleLink>, new_consent_code: u16) -> Self {
        Self {
            inner: Mutex::new(Bf500Session::new(profile, link, new_consent_code)),
        }
    }

    pub fn state(&self) -> SessionState {
        self.inner.lock().unwrap().state()
    }

    pub fn on_connected(&self, now: ScaleDateTime, day_of_week: u8) -> Vec<Action> {
        self.inner.lock().unwrap().on_connected(now, day_of_week)
    }

    pub fn on_notification(&self, characteristic: u16, data: Vec<u8>) -> Vec<Action> {
        self.inner
            .lock()
            .unwrap()
            .on_notification(characteristic, &data)
    }

    pub fn on_idle_timeout(&self) -> Vec<Action> {
        self.inner.lock().unwrap().on_idle_timeout()
    }

    pub fn on_disconnected(&self) -> Vec<Action> {
        self.inner.lock().unwrap().on_disconnected()
    }
}

/// True if an advertised name belongs to a supported scale.
#[uniffi::export]
pub fn is_supported_scale(name: String) -> bool {
    Bf500Session::matches_name(&name)
}

/// Services to scan for / discover.
#[uniffi::export]
pub fn bf500_services() -> Vec<u16> {
    vec![
        gatt::SVC_WEIGHT_SCALE,
        gatt::SVC_BODY_COMPOSITION,
        gatt::SVC_USER_DATA,
        gatt::SVC_CURRENT_TIME,
        gatt::SVC_BATTERY,
        gatt::SVC_BEURER_BF500,
    ]
}

/// 128-bit string form of a 16-bit UUID, for `CBUUID(string:)`.
#[uniffi::export]
pub fn uuid_string(uuid16: u16) -> String {
    gatt::uuid_string(uuid16)
}
