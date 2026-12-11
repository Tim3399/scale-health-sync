# scale-health-sync

> Step on your Bluetooth scale. Your weight and body composition land in Apple Health. No vendor app, no account, no cloud.

[![rust](https://github.com/Tim3399/scale-health-sync/actions/workflows/rust.yml/badge.svg)](https://github.com/Tim3399/scale-health-sync/actions/workflows/rust.yml)
[![ios](https://github.com/Tim3399/scale-health-sync/actions/workflows/ios.yml/badge.svg)](https://github.com/Tim3399/scale-health-sync/actions/workflows/ios.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)

[What it does](#what-it-does) · [Supported scales](#supported-scales) · [Getting started](#getting-started) · [Further reading](#further-reading)

## What it does

scale-health-sync is an iPhone app that talks to a Bluetooth body-composition scale directly and writes every reading to Apple Health.

- **Connect and sync:** open the app, tap sync, step on the scale. The app also picks up readings the scale stored while your phone was away.
- **Apple Health:** weight, BMI, body fat and lean body mass are saved as regular Health samples, so every app that reads Health (fitness apps, dashboards, Shortcuts) sees them.
- **No duplicates:** each reading has a stable ID, so readings the scale sends again are not saved twice.
- **Extra values in the app:** muscle share, body water, bone mass, basal metabolic rate and impedance are shown in the app. They are not written to Apple Health.

> [!NOTE]
> The scale computes body composition from your profile (date of birth, sex, height, activity level). Enter it once in the app before the first sync.

## Supported scales

| Scale | Status |
|---|---|
| Beurer BF 500 | Implemented, tested against recorded protocol captures; not yet confirmed on real hardware |

The protocol core is generic over the Bluetooth Weight Scale, Body Composition and User Data services, so further scales that use these standards can be added with a small vendor layer.

## Your data

Everything stays on your phone. The app has no server, no account and no analytics. It writes only to Apple Health, and it stores only your profile and the scale's user-slot code (in the iOS Keychain).

## Getting started

There is no App Store release. You build the app yourself, on a Mac or with the included GitHub Actions workflow (no Mac needed):

- **With a Mac:** see [Development](docs/development.md).
- **Without a Mac, via TestFlight:** fork the repo and follow [Distribution via TestFlight](docs/testflight.md). This needs a paid Apple Developer Program membership.

## Further reading

- [Architecture](docs/architecture.md): Rust core, Swift app, how a sync runs
- [BF 500 protocol](docs/protocol-bf500.md): services, characteristics, packets, quirks
- [Development](docs/development.md): build, test, test coverage
- [Distribution via TestFlight](docs/testflight.md): CI signing and upload

## Status and license

Early development. The Rust core is covered by unit tests; the iOS layer is only compile-checked in CI and has not been run against a real scale yet.

Licensed under **GPL-3.0-or-later**, see [LICENSE](LICENSE). The BF 500 protocol knowledge and test captures come from [openScale](https://github.com/oliexdev/openScale) (GPL-3.0), mainly `StandardWeightProfileHandler.kt` and `StandardBeurerSanitasHandler.kt`.
