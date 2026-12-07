import Foundation
import HealthKit

/// Writes scale readings to Apple Health. De-duplicates via HKMetadataKeySyncIdentifier,
/// so stored readings that the scale re-sends are not saved twice.
@MainActor
final class HealthWriter: ObservableObject {
    private let store = HKHealthStore()
    @Published private(set) var authorized = false
    @Published private(set) var lastError: String?

    private var types: Set<HKQuantityType> {
        [HKQuantityType(.bodyMass), HKQuantityType(.bodyMassIndex),
         HKQuantityType(.bodyFatPercentage), HKQuantityType(.leanBodyMass)]
    }

    func requestAuthorization() async {
        guard HKHealthStore.isHealthDataAvailable() else { lastError = "Health nicht verfügbar"; return }
        do {
            try await store.requestAuthorization(toShare: types, read: [])
            authorized = true
        } catch {
            lastError = error.localizedDescription
        }
    }

    func save(_ r: ScaleReading) async {
        let date = r.timestamp.flatMap(Self.date(from:)) ?? Date()
        func sample(_ id: HKQuantityTypeIdentifier, _ unit: HKUnit, _ value: Double?) -> HKQuantitySample? {
            guard let value else { return nil }
            let meta: [String: Any] = [HKMetadataKeySyncIdentifier: "\(r.syncId)-\(id.rawValue)",
                                       HKMetadataKeySyncVersion: 1]
            return HKQuantitySample(type: HKQuantityType(id), quantity: HKQuantity(unit: unit, doubleValue: value),
                                    start: date, end: date, metadata: meta)
        }
        let samples = [
            sample(.bodyMass, .gramUnit(with: .kilo), r.weightKg),
            sample(.bodyMassIndex, .count(), r.bmi),
            sample(.bodyFatPercentage, .percent(), r.bodyFatPct.map { $0 / 100 }),
            sample(.leanBodyMass, .gramUnit(with: .kilo), r.leanBodyMassKg),
        ].compactMap { $0 }
        do {
            try await store.save(samples)
        } catch {
            lastError = error.localizedDescription
        }
    }

    static func date(from t: ScaleDateTime) -> Date? {
        Calendar.current.date(from: DateComponents(
            year: Int(t.year), month: Int(t.month), day: Int(t.day),
            hour: Int(t.hour), minute: Int(t.minute), second: Int(t.second)))
    }
}
