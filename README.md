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

## Lokal testen

```sh
cargo test -p scale-core
```

## Herkunft und Lizenz

Das Protokollwissen zur BF 500 stammt aus [openScale](https://github.com/oliexdev/openScale) (GPL-3.0), vor allem aus `StandardWeightProfileHandler.kt` und `StandardBeurerSanitasHandler.kt`. Die Test-Mitschnitte kommen aus dessen Tests. Deshalb steht dieses Projekt unter **GPL-3.0-or-later**.
