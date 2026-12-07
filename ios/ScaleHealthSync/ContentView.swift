import SwiftUI

struct ContentView: View {
    @EnvironmentObject var store: ProfileStore
    @EnvironmentObject var health: HealthWriter
    @EnvironmentObject var scale: ScaleController

    var body: some View {
        NavigationStack {
            Form {
                Section("Waage") {
                    LabeledContent("Status", value: statusText)
                    if let prompt = scale.prompt { Text(prompt).foregroundStyle(.secondary) }
                    if let b = scale.battery { LabeledContent("Batterie", value: "\(b) %") }
                    LabeledContent("Nutzerplatz", value: store.link.map { "P\($0.userIndex)" } ?? "nicht registriert")
                    Button("Jetzt synchronisieren") { scale.sync() }
                        .disabled(!health.authorized)
                }
                if let r = scale.lastReading {
                    Section("Letzte Messung") {
                        LabeledContent("Gewicht", value: String(format: "%.1f kg", r.weightKg))
                        if let v = r.bodyFatPct { LabeledContent("Körperfett", value: String(format: "%.1f %%", v)) }
                        if let v = r.muscleDisplay { LabeledContent("Muskel", value: v) }
                        if let v = r.bodyWaterPct { LabeledContent("Wasser", value: String(format: "%.1f %%", v)) }
                        if let v = r.bmi { LabeledContent("BMI", value: String(format: "%.1f", v)) }
                    }
                }
                Section("Profil (für Körperanalyse)") {
                    DatePicker("Geburtsdatum", selection: $store.birthDate, displayedComponents: .date)
                    Picker("Geschlecht", selection: $store.female) {
                        Text("männlich").tag(false)
                        Text("weiblich").tag(true)
                    }
                    Stepper("Größe: \(store.heightCm) cm", value: $store.heightCm, in: 100...230)
                    Stepper("Aktivität: \(store.activityLevel)", value: $store.activityLevel, in: 1...5)
                    if store.link != nil {
                        Button("Nutzerplatz vergessen", role: .destructive) { store.setLink(nil) }
                    }
                }
                if let e = health.lastError {
                    Section("Health") { Text(e).foregroundStyle(.red) }
                }
            }
            .navigationTitle("Scale Sync")
            .task { await health.requestAuthorization() }
        }
    }

    private var statusText: String {
        switch scale.status {
        case .idle: return "bereit"
        case .bluetoothOff: return "Bluetooth aus"
        case .scanning: return "suche Waage …"
        case .connecting: return "verbinde …"
        case let .working(s): return "\(s)"
        case let .done(n): return "fertig, \(n) Messung(en) gespeichert"
        case let .failed(msg): return msg
        }
    }
}

private extension ScaleReading {
    var muscleDisplay: String? { musclePct.map { String(format: "%.1f %%", $0) } }
}
