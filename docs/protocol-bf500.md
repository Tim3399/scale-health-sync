# Beurer BF 500 protocol

Source: openScale `StandardWeightProfileHandler.kt` and `StandardBeurerSanitasHandler.kt`.

## Services and characteristics

| Service | Characteristic | Use |
|---|---|---|
| Weight Scale 0x181D | Weight Measurement 0x2A9D | weight, time stamp, user, BMI, height (indication) |
| Body Composition 0x181B | Body Composition Measurement 0x2A9C | fat, BMR, muscle, soft lean, water, impedance (indication) |
| User Data 0x181C | User Control Point 0x2A9F | register user, consent (indication) |
| | Date of Birth 0x2A85, Gender 0x2A8C, Height 0x2A8E, Change Increment 0x2A99 | profile |
| Current Time 0x1805 | Current Time 0x2A2B | set the scale clock |
| Battery 0x180F | Battery Level 0x2A19 | battery |
| Beurer 0xFFFF | 0xFFF1 user list, 0xFFF2 activity level (1–5), 0xFFF4 take measurement (write 0x00) | vendor |

## Packet details

- Masses: 0.005 kg resolution, or 0.01 lb when the imperial flag is set.
- Weight or body fat 0xFFFF means "Measurement Unsuccessful"; such readings are dropped.
- Body fat 0 means "no analysis" (e.g. no bare-foot contact); only weight is stored.
- Basal metabolic rate arrives in kJ and is converted to kcal.

## Quirks

- Readings stored on the scale are sent as normal 2A9D/2A9C pairs during consent, with no end marker ([openScale #1580](https://github.com/oliexdev/openScale/issues/1580)).
- After a battery change the scale forgets its users; consent then fails and a new registration is needed ([ble-scale-sync PR #505](https://github.com/KristianP26/ble-scale-sync/pull/505)).
