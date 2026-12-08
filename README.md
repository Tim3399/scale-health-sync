# scale-health-sync

Eigene iOS-App, die Bluetooth-Körperwaagen direkt ausliest und die Werte in Apple Health schreibt, ohne Hersteller-App. Die erste unterstützte Waage ist die **Beurer BF 500**.

## Aufbau

| Pfad | Inhalt |
|---|---|
| `crates/scale-core` | Rust, ohne eigene I/O: Protokollablauf (Registrierung, Consent, Profil, Messung, gespeicherte Messungen), Parser für 0x2A9D/0x2A9C/0x2A9F, Zusammenführen der Werte, abgeleitete Werte. Mit Unit-Tests auf echten BF500-Mitschnitten. |
| `uniffi-bindgen` | Erzeugt die Swift-Bindings (UniFFI 0.33). |
| `ios/` | SwiftUI-App: CoreBluetooth führt die Aktionen aus dem Rust-Core aus, HealthKit speichert die Werte. Das Xcode-Projekt wird mit XcodeGen aus `project.yml` erzeugt. |
| `scripts/build-xcframework.sh` | Baut Rust für iOS-Gerät und Simulator, erzeugt die Bindings und das XCFramework (nur auf macOS). |
| `.github/workflows` | `rust.yml` testet unter Linux. `ios.yml` baut unter macOS für den Simulator und lädt bei manuellem Start oder monatlich zu TestFlight hoch. |

Apple Health bekommt: Gewicht, BMI, Körperfett und fettfreie Masse. Muskelanteil, Wasser, Knochenmasse, Grundumsatz und Impedanz zeigt nur die App an.

## TestFlight einrichten (einmalig)

1. Mitglied im Apple Developer Program werden.
2. In App Store Connect die App mit der Bundle-ID anlegen (Standard `io.github.tim3399.scalehealthsync`, anpassbar über die Repo-Variable `BUNDLE_ID`).
3. Unter App Store Connect, Users and Access, Integrations einen API-Key erstellen (Rolle Admin, damit die Signierung automatisch klappt).
4. Im GitHub-Repo eintragen:
   - Variable `DEVELOPMENT_TEAM`: deine Team-ID
   - Secrets `ASC_KEY_ID`, `ASC_ISSUER_ID` und `ASC_KEY_P8` (Inhalt der .p8-Datei)
5. Unter Actions, ios, „Run workflow“ starten. Der Build erscheint danach in TestFlight.

## Wie eine Synchronisierung abläuft

Der Rust-Core macht selbst kein Bluetooth. Swift meldet Ereignisse (`on_connected`, `on_notification`, `on_idle_timeout`, `on_disconnected`), und Rust gibt eine Liste von `Action`s zurück, die Swift der Reihe nach ausführt.

1. **Verbinden:** Benachrichtigungen für Gewicht (2A9D), Körperanalyse (2A9C), User Control Point (2A9F) und Batterie einschalten, dann die Uhr der Waage stellen.
2. **Ohne gespeicherten Nutzerplatz:** `REGISTER_NEW_USER` mit einem zufälligen 4-stelligen Code. Die Waage antwortet mit der Platznummer, die App speichert Platz und Code in der Keychain.
3. **Consent** mit Platz und Code. Nur nach einer neuen Registrierung schreibt die App auch das Profil (Geburtsdatum, Geschlecht, Größe, Aktivität).
4. **Messen:** 0x00 auf 0xFFF4 schreiben. Gespeicherte und neue Messungen kommen als 2A9D, danach 2A9C.
5. **Ende:** Die Waage sendet kein Ende-Signal. Nach 8 s Stille trennt die App die Verbindung. Kommt schon bei Registrierung oder Consent keine Antwort, bricht sie mit `Timeout` ab.

Fehlerfälle: Wenn die Waage den Consent ablehnt (z. B. nach einem Batteriewechsel), vergisst die App den Platz und registriert sich beim nächsten Sync neu. Sind alle Plätze belegt, meldet sie das.

## Entwickeln

Rust-Tests laufen überall (Windows, Linux, macOS):

```sh
cargo test -p scale-core
cargo clippy -p scale-core --all-features --all-targets -- -D warnings
```

Die App lässt sich nur auf einem Mac mit Xcode bauen (oder über den Workflow `ios`):

```sh
scripts/build-xcframework.sh      # Rust → ios/Generated/ (XCFramework + Swift-Bindings)
cd ios && xcodegen generate       # erzeugt ScaleHealthSync.xcodeproj
open ScaleHealthSync.xcodeproj
```

## Was die Tests abdecken

Die Tests liegen jeweils am Ende jeder Datei in `crates/scale-core/src/` (`#[cfg(test)]`).

| Datei | Prüft |
|---|---|
| `parse.rs` | Echte BF500/openScale-Mitschnitte, Imperial-Einheiten, alle optionalen Felder, „Measurement Unsuccessful“ (0xFFFF), Kalender-Grenzfälle, abgeschnittene oder kaputte Pakete (kein Panic) |
| `measurement.rs` | Gewicht und Analyse zusammenführen, mehrere gespeicherte Messungen hintereinander, gleiche Sync-ID bei erneut gesendeten Messungen, Messung ohne Analyse, fremder Nutzer, abweichender Zeitstempel |
| `session.rs` | Erstregistrierung, bekannter Nutzerplatz, abgelehnter Consent, volle Plätze, doppelte oder verspätete Antworten, Timeouts, Disconnect mit offener Messung, begrenzte Profilwerte |
| `commands.rs` | Byte-Layout aller Schreibbefehle |

## Bekannte Grenzen

- Die App ist noch nicht an einer echten BF 500 getestet. Die Testdaten sind Mitschnitte aus openScale.
- Wer das Profil nach der Registrierung ändert, muss zurzeit „Nutzerplatz vergessen“ tippen und neu synchronisieren, damit die Waage die neuen Werte bekommt.
- Hat die Uhr der Waage keine Zeit, landet die Messung mit dem Zeitpunkt des Syncs in Apple Health.
- Für die Swift-Schicht gibt es keine Tests, CI prüft nur, ob sie kompiliert.

## Herkunft und Lizenz

Das Protokollwissen zur BF 500 stammt aus [openScale](https://github.com/oliexdev/openScale) (GPL-3.0), vor allem aus `StandardWeightProfileHandler.kt` und `StandardBeurerSanitasHandler.kt`. Die Test-Mitschnitte kommen aus dessen Tests. Deshalb steht dieses Projekt unter **GPL-3.0-or-later**.
