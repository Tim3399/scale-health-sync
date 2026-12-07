import Foundation
import Security

/// User profile (UserDefaults) and the scale slot link (Keychain).
@MainActor
final class ProfileStore: ObservableObject {
    @Published var birthDate: Date { didSet { save() } }
    @Published var female: Bool { didSet { save() } }
    @Published var heightCm: Int { didSet { save() } }
    @Published var activityLevel: Int { didSet { save() } }
    @Published private(set) var link: ScaleLink?

    private let defaults = UserDefaults.standard

    init() {
        birthDate = defaults.object(forKey: "birthDate") as? Date
            ?? Calendar.current.date(from: DateComponents(year: 1990, month: 1, day: 1))!
        female = defaults.bool(forKey: "female")
        heightCm = defaults.object(forKey: "heightCm") as? Int ?? 180
        activityLevel = defaults.object(forKey: "activityLevel") as? Int ?? 3
        link = Keychain.loadLink()
    }

    var isProfileComplete: Bool { heightCm > 0 }

    var profile: UserProfile {
        let c = Calendar.current.dateComponents([.year, .month, .day], from: birthDate)
        return UserProfile(
            birthYear: UInt16(c.year ?? 1990), birthMonth: UInt8(c.month ?? 1), birthDay: UInt8(c.day ?? 1),
            female: female, heightCm: UInt16(clamping: heightCm), activityLevel: UInt8(clamping: activityLevel))
    }

    func setLink(_ l: ScaleLink?) {
        link = l
        Keychain.saveLink(l)
    }

    private func save() {
        defaults.set(birthDate, forKey: "birthDate")
        defaults.set(female, forKey: "female")
        defaults.set(heightCm, forKey: "heightCm")
        defaults.set(activityLevel, forKey: "activityLevel")
    }
}

enum Keychain {
    private static let account = "bf500-link"

    static func saveLink(_ link: ScaleLink?) {
        let base: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                   kSecAttrAccount as String: account]
        SecItemDelete(base as CFDictionary)
        guard let link else { return }
        var item = base
        item[kSecValueData as String] = Data([link.userIndex] + withUnsafeBytes(of: link.consentCode.littleEndian, Array.init))
        item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        SecItemAdd(item as CFDictionary, nil)
    }

    static func loadLink() -> ScaleLink? {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                kSecAttrAccount as String: account,
                                kSecReturnData as String: true]
        var out: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess,
              let d = out as? Data, d.count == 3 else { return nil }
        return ScaleLink(userIndex: d[0], consentCode: UInt16(d[1]) | UInt16(d[2]) << 8)
    }
}
