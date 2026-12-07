//! Sans-IO connection logic for the Beurer BF 500.
//!
//! The app owns Bluetooth: it feeds events in (`on_connected`, `on_notification`, …) and
//! executes the returned [`Action`]s in order. No I/O, clock or randomness happens here,
//! so the whole flow is unit-testable without a phone or a scale.
//!
//! Flow (after openScale `StandardWeightProfileHandler` / `StandardBeurerSanitasHandler`):
//! 1. Subscribe to 2A9D, 2A9C, 2A9F (indication) and battery; set the scale clock.
//! 2. Known slot → CONSENT(index, code). Unknown → REGISTER_NEW_USER(code), then CONSENT.
//! 3. After a fresh registration: write the user profile (DOB, gender, height, change
//!    increment, activity level).
//! 4. Write 0x00 to 0xFFF4 to start a weigh-in. Stored readings arrive as ordinary
//!    2A9D/2A9C packets without an end marker, so the app calls `on_idle_timeout` after a
//!    few quiet seconds and disconnects.

use crate::commands;
use crate::gatt::*;
use crate::measurement::{Assembler, ScaleReading};
use crate::parse::{
    ScaleDateTime, UCP_OP_CONSENT, UCP_OP_REGISTER_NEW_USER, UcpResult, parse_body_composition,
    parse_ucp_response, parse_weight,
};

/// Data the scale needs for its body-composition formula.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct UserProfile {
    pub birth_year: u16,
    pub birth_month: u8,
    pub birth_day: u8,
    pub female: bool,
    pub height_cm: u16,
    /// 1 (low) … 5 (very high).
    pub activity_level: u8,
}

/// A user slot on the scale and its consent code. The app stores this (Keychain) after
/// [`Action::LinkEstablished`] and passes it back on the next connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct ScaleLink {
    pub user_index: u8,
    pub consent_code: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum SessionState {
    Idle,
    Registering,
    Authorizing,
    /// Authorized; waiting for stored readings or the user stepping on.
    Measuring,
    Finished,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum SessionError {
    /// The scale refused the stored consent (e.g. its memory was wiped by a battery change).
    /// Forget the link and connect again to register a new slot.
    LinkRejected {
        result: UcpResult,
    },
    /// Registration failed; with `OperationFailed` all user slots are taken.
    RegistrationFailed {
        result: UcpResult,
    },
    MalformedPacket {
        characteristic: u16,
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum Action {
    EnableNotifications {
        service: u16,
        characteristic: u16,
    },
    Write {
        service: u16,
        characteristic: u16,
        value: Vec<u8>,
    },
    Read {
        service: u16,
        characteristic: u16,
    },
    /// Persist this link; it replaces any older one.
    LinkEstablished {
        link: ScaleLink,
    },
    /// Delete the stored link.
    ForgetLink,
    /// Ask the user to step on the scale (first time: barefoot for the reference reading).
    PromptStepOn {
        first_reference: bool,
    },
    MeasurementReady {
        measurement: ScaleReading,
    },
    BatteryLevel {
        percent: u8,
    },
    StateChanged {
        state: SessionState,
    },
    Error {
        error: SessionError,
    },
    /// Nothing more to do; the app should disconnect.
    Disconnect,
}

pub struct Bf500Session {
    profile: UserProfile,
    link: Option<ScaleLink>,
    pending_consent: u16,
    newly_registered: bool,
    state: SessionState,
    assembler: Assembler,
}

impl Bf500Session {
    /// `new_consent_code` (0‥9999) is only used if no `link` exists; the app should pass a
    /// random value.
    pub fn new(profile: UserProfile, link: Option<ScaleLink>, new_consent_code: u16) -> Self {
        Self {
            profile,
            link,
            pending_consent: new_consent_code % 10_000,
            newly_registered: false,
            state: SessionState::Idle,
            assembler: Assembler::new("bf500"),
        }
    }

    pub fn state(&self) -> SessionState {
        self.state
    }

    /// Does an advertised device name belong to this driver?
    pub fn matches_name(name: &str) -> bool {
        name.to_ascii_lowercase().replace(' ', "").contains("bf500")
    }

    fn set_state(&mut self, s: SessionState, out: &mut Vec<Action>) {
        if self.state != s {
            self.state = s;
            out.push(Action::StateChanged { state: s });
        }
    }

    /// Call once services are discovered. `now` is local time, `day_of_week` 1=Mon…7=Sun.
    pub fn on_connected(&mut self, now: ScaleDateTime, day_of_week: u8) -> Vec<Action> {
        let mut out = vec![
            Action::EnableNotifications {
                service: SVC_WEIGHT_SCALE,
                characteristic: CHR_WEIGHT_MEASUREMENT,
            },
            Action::EnableNotifications {
                service: SVC_BODY_COMPOSITION,
                characteristic: CHR_BODY_COMPOSITION_MEASUREMENT,
            },
            Action::EnableNotifications {
                service: SVC_USER_DATA,
                characteristic: CHR_USER_CONTROL_POINT,
            },
            Action::EnableNotifications {
                service: SVC_BATTERY,
                characteristic: CHR_BATTERY_LEVEL,
            },
            Action::Write {
                service: SVC_CURRENT_TIME,
                characteristic: CHR_CURRENT_TIME,
                value: commands::current_time(now, day_of_week),
            },
            Action::Read {
                service: SVC_BATTERY,
                characteristic: CHR_BATTERY_LEVEL,
            },
        ];
        match self.link {
            Some(link) => {
                self.set_state(SessionState::Authorizing, &mut out);
                out.push(ucp(commands::consent(link.user_index, link.consent_code)));
            }
            None => {
                self.set_state(SessionState::Registering, &mut out);
                out.push(ucp(commands::register_new_user(self.pending_consent)));
            }
        }
        out
    }

    pub fn on_notification(&mut self, characteristic: u16, data: &[u8]) -> Vec<Action> {
        let mut out = Vec::new();
        match characteristic {
            CHR_USER_CONTROL_POINT => self.handle_ucp(data, &mut out),
            CHR_WEIGHT_MEASUREMENT => match parse_weight(data) {
                Ok(w) => out.extend(self.assembler.on_weight(&w).map(ready)),
                Err(e) => out.push(malformed(characteristic, e)),
            },
            CHR_BODY_COMPOSITION_MEASUREMENT => match parse_body_composition(data) {
                Ok(c) => out.extend(self.assembler.on_composition(&c).into_iter().map(ready)),
                Err(e) => out.push(malformed(characteristic, e)),
            },
            CHR_BATTERY_LEVEL => {
                if let Some(&p) = data.first() {
                    out.push(Action::BatteryLevel { percent: p });
                }
            }
            _ => {}
        }
        out
    }

    fn handle_ucp(&mut self, data: &[u8], out: &mut Vec<Action>) {
        let resp = match parse_ucp_response(data) {
            Ok(Some(r)) => r,
            Ok(None) => return,
            Err(e) => return out.push(malformed(CHR_USER_CONTROL_POINT, e)),
        };
        match (resp.request_opcode, resp.result) {
            (UCP_OP_REGISTER_NEW_USER, UcpResult::Success) => {
                let link = ScaleLink {
                    user_index: resp.user_index.unwrap_or(0),
                    consent_code: self.pending_consent,
                };
                self.link = Some(link);
                self.newly_registered = true;
                out.push(Action::LinkEstablished { link });
                self.set_state(SessionState::Authorizing, out);
                out.push(ucp(commands::consent(link.user_index, link.consent_code)));
            }
            (UCP_OP_REGISTER_NEW_USER, result) => {
                out.push(Action::Error {
                    error: SessionError::RegistrationFailed { result },
                });
                self.set_state(SessionState::Failed, out);
                out.push(Action::Disconnect);
            }
            (UCP_OP_CONSENT, UcpResult::Success) => {
                if self.newly_registered {
                    self.write_profile(out);
                }
                self.set_state(SessionState::Measuring, out);
                out.push(Action::PromptStepOn {
                    first_reference: self.newly_registered,
                });
                out.push(Action::Write {
                    service: SVC_BEURER_BF500,
                    characteristic: CHR_BF500_TAKE_MEASUREMENT,
                    value: commands::take_measurement(),
                });
            }
            (UCP_OP_CONSENT, result) => {
                self.link = None;
                out.push(Action::ForgetLink);
                out.push(Action::Error {
                    error: SessionError::LinkRejected { result },
                });
                self.set_state(SessionState::Failed, out);
                out.push(Action::Disconnect);
            }
            _ => {}
        }
    }

    fn write_profile(&self, out: &mut Vec<Action>) {
        let p = &self.profile;
        let uds = |chr, value| Action::Write {
            service: SVC_USER_DATA,
            characteristic: chr,
            value,
        };
        out.push(uds(
            CHR_USER_DATE_OF_BIRTH,
            commands::date_of_birth(p.birth_year, p.birth_month, p.birth_day),
        ));
        out.push(uds(CHR_USER_GENDER, commands::gender(p.female)));
        out.push(uds(CHR_USER_HEIGHT, commands::height_cm(p.height_cm)));
        out.push(uds(
            CHR_DATABASE_CHANGE_INCREMENT,
            commands::change_increment(1),
        ));
        out.push(Action::Write {
            service: SVC_BEURER_BF500,
            characteristic: CHR_BF500_ACTIVITY,
            value: commands::activity_level(p.activity_level),
        });
    }

    /// Call after a few seconds without notifications while `Measuring`: the BF 500 sends
    /// no end marker for stored readings.
    pub fn on_idle_timeout(&mut self) -> Vec<Action> {
        let mut out: Vec<Action> = self.assembler.flush().map(ready).into_iter().collect();
        if self.state == SessionState::Measuring {
            self.set_state(SessionState::Finished, &mut out);
            out.push(Action::Disconnect);
        }
        out
    }

    pub fn on_disconnected(&mut self) -> Vec<Action> {
        let mut out: Vec<Action> = self.assembler.flush().map(ready).into_iter().collect();
        if !matches!(self.state, SessionState::Failed | SessionState::Finished) {
            self.set_state(SessionState::Idle, &mut out);
        }
        out
    }
}

fn ucp(value: Vec<u8>) -> Action {
    Action::Write {
        service: SVC_USER_DATA,
        characteristic: CHR_USER_CONTROL_POINT,
        value,
    }
}

fn ready(measurement: ScaleReading) -> Action {
    Action::MeasurementReady { measurement }
}

fn malformed(characteristic: u16, e: crate::parse::ParseError) -> Action {
    Action::Error {
        error: SessionError::MalformedPacket {
            characteristic,
            detail: e.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::hex;

    fn profile() -> UserProfile {
        UserProfile {
            birth_year: 1990,
            birth_month: 5,
            birth_day: 17,
            female: false,
            height_cm: 185,
            activity_level: 3,
        }
    }
    const NOW: ScaleDateTime = ScaleDateTime {
        year: 2026,
        month: 12,
        day: 7,
        hour: 17,
        minute: 0,
        second: 0,
    };

    fn writes_to(actions: &[Action], chr: u16) -> Vec<Vec<u8>> {
        actions
            .iter()
            .filter_map(|a| match a {
                Action::Write {
                    characteristic,
                    value,
                    ..
                } if *characteristic == chr => Some(value.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn first_connection_registers_and_writes_profile() {
        let mut s = Bf500Session::new(profile(), None, 4321);
        let a = s.on_connected(NOW, 1);
        assert_eq!(
            writes_to(&a, CHR_USER_CONTROL_POINT),
            vec![commands::register_new_user(4321)]
        );
        assert_eq!(s.state(), SessionState::Registering);

        let a = s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x01, 0x01, 0x02]);
        let link = ScaleLink {
            user_index: 2,
            consent_code: 4321,
        };
        assert!(a.contains(&Action::LinkEstablished { link }));
        assert_eq!(
            writes_to(&a, CHR_USER_CONTROL_POINT),
            vec![commands::consent(2, 4321)]
        );

        let a = s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x02, 0x01]);
        assert_eq!(writes_to(&a, CHR_USER_HEIGHT), vec![vec![185, 0]]);
        assert_eq!(writes_to(&a, CHR_BF500_ACTIVITY), vec![vec![3]]);
        assert_eq!(writes_to(&a, CHR_BF500_TAKE_MEASUREMENT), vec![vec![0]]);
        assert!(a.contains(&Action::PromptStepOn {
            first_reference: true
        }));
        assert_eq!(s.state(), SessionState::Measuring);
    }

    #[test]
    fn known_link_consents_and_reads_history() {
        let link = ScaleLink {
            user_index: 1,
            consent_code: 1234,
        };
        let mut s = Bf500Session::new(profile(), Some(link), 0);
        let a = s.on_connected(NOW, 1);
        assert_eq!(
            writes_to(&a, CHR_USER_CONTROL_POINT),
            vec![commands::consent(1, 1234)]
        );

        let a = s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x02, 0x01]);
        assert!(
            writes_to(&a, CHR_USER_HEIGHT).is_empty(),
            "profile only after registration"
        );

        // Stored reading + live reading arrive as normal packets.
        assert!(
            s.on_notification(
                CHR_WEIGHT_MEASUREMENT,
                &hex("0E EC 36 EA 07 0A 11 0F 0A 1C 01 EB 00 C2 06")
            )
            .is_empty()
        );
        let a = s.on_notification(
            CHR_BODY_COMPOSITION_MEASUREMENT,
            &hex("98 03 00 00 CE 1A 00 00 00 00 00 00 00 00"),
        );
        assert!(
            matches!(&a[..], [Action::MeasurementReady { measurement }] if (measurement.weight_kg - 70.3).abs() < 0.01)
        );

        let a = s.on_idle_timeout();
        assert!(a.contains(&Action::Disconnect));
        assert_eq!(s.state(), SessionState::Finished);
    }

    #[test]
    fn rejected_consent_forgets_link() {
        let mut s = Bf500Session::new(
            profile(),
            Some(ScaleLink {
                user_index: 1,
                consent_code: 1,
            }),
            0,
        );
        s.on_connected(NOW, 1);
        let a = s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x02, 0x05]);
        assert!(a.contains(&Action::ForgetLink));
        assert!(a.contains(&Action::Disconnect));
        assert_eq!(s.state(), SessionState::Failed);
    }

    #[test]
    fn slots_full() {
        let mut s = Bf500Session::new(profile(), None, 1);
        s.on_connected(NOW, 1);
        let a = s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x01, 0x04]);
        assert!(a.contains(&Action::Error {
            error: SessionError::RegistrationFailed {
                result: UcpResult::OperationFailed
            }
        }));
    }

    #[test]
    fn name_matching() {
        assert!(Bf500Session::matches_name("BF500"));
        assert!(Bf500Session::matches_name("Beurer BF 500"));
        assert!(!Bf500Session::matches_name("BF600"));
    }
}
