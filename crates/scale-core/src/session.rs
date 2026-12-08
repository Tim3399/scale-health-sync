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
    /// Not connected / nothing in progress.
    Idle,
    /// Waiting for the answer to REGISTER_NEW_USER.
    Registering,
    /// Waiting for the answer to CONSENT.
    Authorizing,
    /// Authorized; waiting for stored readings or the user stepping on.
    Measuring,
    /// Session ended normally; the app disconnects.
    Finished,
    /// Session ended with an error; see the preceding [`Action::Error`].
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Why a session failed.
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum SessionError {
    /// The scale refused the stored consent (e.g. its memory was wiped by a battery change).
    /// Forget the link and connect again to register a new slot.
    LinkRejected { result: UcpResult },
    /// Registration failed; with `OperationFailed` all user slots are taken.
    RegistrationFailed { result: UcpResult },
    /// A packet could not be decoded.
    MalformedPacket {
        /// 16-bit UUID of the characteristic that sent it.
        characteristic: u16,
        /// Human-readable reason.
        detail: String,
    },
    /// The scale did not answer while the session was in `state`.
    Timeout {
        /// State the session was stuck in.
        state: SessionState,
    },
}

#[derive(Debug, Clone, PartialEq)]
/// What the app must do next. Execute in order; each GATT action should wait for its
/// CoreBluetooth callback before the next one starts.
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum Action {
    /// Enable notifications/indications on a characteristic.
    EnableNotifications { service: u16, characteristic: u16 },
    /// Write `value` to a characteristic (with response where supported).
    Write {
        service: u16,
        characteristic: u16,
        value: Vec<u8>,
    },
    /// Read a characteristic; the value comes back through `on_notification`.
    Read { service: u16, characteristic: u16 },
    /// Persist this link; it replaces any older one.
    LinkEstablished { link: ScaleLink },
    /// Delete the stored link.
    ForgetLink,
    /// Ask the user to step on the scale (first time: barefoot for the reference reading).
    PromptStepOn { first_reference: bool },
    /// A complete reading to store (Apple Health, UI).
    MeasurementReady { measurement: ScaleReading },
    /// Battery level in percent.
    BatteryLevel { percent: u8 },
    /// The session moved to a new state.
    StateChanged { state: SessionState },
    /// Something went wrong; followed by `Disconnect` unless the session can continue.
    Error { error: SessionError },
    /// Nothing more to do; the app should disconnect.
    Disconnect,
}

/// Connection state machine for one BF 500 connection. Create a new one per connection.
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
        // Only react to the answer we are waiting for; repeated or late indications
        // (e.g. a second consent success) must not re-trigger writes.
        match (self.state, resp.request_opcode, resp.result) {
            (SessionState::Registering, UCP_OP_REGISTER_NEW_USER, UcpResult::Success) => {
                let Some(user_index) = resp.user_index else {
                    // Without a slot index we cannot consent: give up cleanly.
                    return self.fail(
                        SessionError::MalformedPacket {
                            characteristic: CHR_USER_CONTROL_POINT,
                            detail: "register response without user index".into(),
                        },
                        out,
                    );
                };
                let link = ScaleLink {
                    user_index,
                    consent_code: self.pending_consent,
                };
                self.link = Some(link);
                self.newly_registered = true;
                out.push(Action::LinkEstablished { link });
                self.set_state(SessionState::Authorizing, out);
                out.push(ucp(commands::consent(link.user_index, link.consent_code)));
            }
            (SessionState::Registering, UCP_OP_REGISTER_NEW_USER, result) => {
                self.fail(SessionError::RegistrationFailed { result }, out);
            }
            (SessionState::Authorizing, UCP_OP_CONSENT, UcpResult::Success) => {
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
            (SessionState::Authorizing, UCP_OP_CONSENT, result) => {
                self.link = None;
                out.push(Action::ForgetLink);
                self.fail(SessionError::LinkRejected { result }, out);
            }
            _ => {}
        }
    }

    fn fail(&mut self, error: SessionError, out: &mut Vec<Action>) {
        out.push(Action::Error { error });
        self.set_state(SessionState::Failed, out);
        out.push(Action::Disconnect);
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

    /// Call after a few seconds without any notification. While `Measuring` this ends the
    /// session normally (the BF 500 sends no end marker for stored readings); while
    /// `Registering`/`Authorizing` it fails with [`SessionError::Timeout`].
    pub fn on_idle_timeout(&mut self) -> Vec<Action> {
        let mut out: Vec<Action> = self.assembler.flush().map(ready).into_iter().collect();
        match self.state {
            SessionState::Measuring => {
                self.set_state(SessionState::Finished, &mut out);
                out.push(Action::Disconnect);
            }
            // The scale never answered registration/consent: don't hang connected.
            state @ (SessionState::Registering | SessionState::Authorizing) => {
                self.fail(SessionError::Timeout { state }, &mut out);
            }
            SessionState::Idle | SessionState::Finished | SessionState::Failed => {}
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
    fn authorized(link: Option<ScaleLink>) -> Bf500Session {
        let mut s = Bf500Session::new(profile(), link, 4321);
        s.on_connected(NOW, 1);
        if link.is_none() {
            s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x01, 0x01, 0x02]);
        }
        s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x02, 0x01]);
        assert_eq!(s.state(), SessionState::Measuring);
        s
    }

    #[test]
    fn on_connected_subscribes_before_first_ucp_write() {
        // CoreBluetooth needs the 2A9F indication enabled before the scale can answer.
        let mut s = Bf500Session::new(profile(), None, 1);
        let a = s.on_connected(NOW, 1);
        let sub = a
            .iter()
            .position(|x| matches!(x, Action::EnableNotifications { characteristic, .. } if *characteristic == CHR_USER_CONTROL_POINT))
            .unwrap();
        let write = a
            .iter()
            .position(|x| matches!(x, Action::Write { characteristic, .. } if *characteristic == CHR_USER_CONTROL_POINT))
            .unwrap();
        assert!(sub < write);
        assert_eq!(
            writes_to(&a, CHR_CURRENT_TIME),
            vec![commands::current_time(NOW, 1)]
        );
    }

    #[test]
    fn duplicate_consent_success_is_ignored() {
        let mut s = authorized(None);
        let a = s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x02, 0x01]);
        assert!(
            a.is_empty(),
            "second consent must not re-write profile: {a:?}"
        );
    }

    #[test]
    fn late_register_response_after_consent_is_ignored() {
        let mut s = authorized(None);
        assert!(
            s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x01, 0x01, 0x05])
                .is_empty()
        );
    }

    #[test]
    fn register_success_without_index_fails_cleanly() {
        let mut s = Bf500Session::new(profile(), None, 1);
        s.on_connected(NOW, 1);
        let a = s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x01, 0x01]);
        assert!(
            !a.iter()
                .any(|x| matches!(x, Action::LinkEstablished { .. }))
        );
        assert!(a.contains(&Action::Disconnect));
        assert_eq!(s.state(), SessionState::Failed);
    }

    #[test]
    fn registration_rejected_with_other_codes() {
        for code in [0x02, 0x03, 0x05, 0x99] {
            let mut s = Bf500Session::new(profile(), None, 1);
            s.on_connected(NOW, 1);
            let a = s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x01, code]);
            assert!(a.contains(&Action::Error {
                error: SessionError::RegistrationFailed {
                    result: UcpResult::from(code)
                }
            }));
            assert_eq!(s.state(), SessionState::Failed);
        }
    }

    #[test]
    fn operation_failed_consent_also_forgets_link() {
        // openScale PR #505: after a battery change consent answers OPERATION_FAILED.
        let mut s = Bf500Session::new(
            profile(),
            Some(ScaleLink {
                user_index: 1,
                consent_code: 1,
            }),
            0,
        );
        s.on_connected(NOW, 1);
        let a = s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x02, 0x04]);
        assert!(a.contains(&Action::ForgetLink));
        assert!(a.contains(&Action::Error {
            error: SessionError::LinkRejected {
                result: UcpResult::OperationFailed
            }
        }));
    }

    #[test]
    fn timeout_while_waiting_for_scale_fails() {
        let mut s = Bf500Session::new(profile(), None, 1);
        s.on_connected(NOW, 1);
        let a = s.on_idle_timeout();
        assert!(a.contains(&Action::Error {
            error: SessionError::Timeout {
                state: SessionState::Registering
            }
        }));
        assert!(a.contains(&Action::Disconnect));

        let mut s = Bf500Session::new(
            profile(),
            Some(ScaleLink {
                user_index: 1,
                consent_code: 1,
            }),
            0,
        );
        s.on_connected(NOW, 1);
        let a = s.on_idle_timeout();
        assert!(a.contains(&Action::Error {
            error: SessionError::Timeout {
                state: SessionState::Authorizing
            }
        }));
    }

    #[test]
    fn timeout_when_idle_or_finished_does_nothing() {
        let mut s = Bf500Session::new(profile(), None, 1);
        assert!(s.on_idle_timeout().is_empty());
        let mut s = authorized(None);
        s.on_idle_timeout();
        assert!(s.on_idle_timeout().is_empty(), "second timeout is a no-op");
    }

    #[test]
    fn disconnect_flushes_unpaired_weight() {
        let mut s = authorized(Some(ScaleLink {
            user_index: 1,
            consent_code: 1,
        }));
        s.on_notification(
            CHR_WEIGHT_MEASUREMENT,
            &hex("0E EC 36 EA 07 0A 11 0F 0A 1C 01 EB 00 C2 06"),
        );
        let a = s.on_disconnected();
        assert!(
            matches!(&a[0], Action::MeasurementReady { measurement } if (measurement.weight_kg - 70.3).abs() < 0.01)
        );
        assert_eq!(s.state(), SessionState::Idle);
    }

    #[test]
    fn malformed_measurement_reports_error_but_keeps_session() {
        let mut s = authorized(None);
        let a = s.on_notification(CHR_WEIGHT_MEASUREMENT, &[0x0E, 0xA8]);
        assert!(matches!(
            &a[..],
            [Action::Error {
                error: SessionError::MalformedPacket {
                    characteristic: CHR_WEIGHT_MEASUREMENT,
                    ..
                }
            }]
        ));
        assert_eq!(s.state(), SessionState::Measuring);
    }

    #[test]
    fn battery_unknown_and_empty_notifications() {
        let mut s = Bf500Session::new(profile(), None, 1);
        assert_eq!(
            s.on_notification(CHR_BATTERY_LEVEL, &[87]),
            vec![Action::BatteryLevel { percent: 87 }]
        );
        assert!(s.on_notification(CHR_BATTERY_LEVEL, &[]).is_empty());
        assert!(s.on_notification(0x1234, &[1, 2, 3]).is_empty());
        assert!(
            s.on_notification(CHR_USER_CONTROL_POINT, &[0x01, 0x02])
                .is_empty(),
            "non-response opcode"
        );
    }

    #[test]
    fn consent_code_is_kept_to_four_digits() {
        let mut s = Bf500Session::new(profile(), None, 12_345);
        let a = s.on_connected(NOW, 1);
        assert_eq!(
            writes_to(&a, CHR_USER_CONTROL_POINT),
            vec![commands::register_new_user(2_345)]
        );
    }

    #[test]
    fn profile_values_are_clamped() {
        let mut p = profile();
        p.activity_level = 0;
        p.height_cm = 999;
        let mut s = Bf500Session::new(p, None, 1);
        s.on_connected(NOW, 1);
        s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x01, 0x01, 0x00]);
        let a = s.on_notification(CHR_USER_CONTROL_POINT, &[0x20, 0x02, 0x01]);
        assert_eq!(writes_to(&a, CHR_BF500_ACTIVITY), vec![vec![1]]);
        assert_eq!(
            writes_to(&a, CHR_USER_HEIGHT),
            vec![300u16.to_le_bytes().to_vec()]
        );
    }
}
