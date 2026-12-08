import CoreBluetooth
import Foundation

/// CoreBluetooth I/O for the Rust `ScaleSession`. Executes the session's actions one at a
/// time (each GATT operation waits for its callback) and feeds notifications back in.
@MainActor
final class ScaleController: NSObject, ObservableObject {
    enum Status: Equatable {
        case idle, bluetoothOff, scanning, connecting, working(SessionState), done(Int), failed(String)
    }

    @Published private(set) var status: Status = .idle
    @Published private(set) var battery: Int?
    @Published private(set) var lastReading: ScaleReading?
    @Published private(set) var prompt: String?

    private static var instance: ScaleController?
    static func shared(store: ProfileStore, health: HealthWriter) -> ScaleController {
        if let i = instance { return i }
        let i = ScaleController(store: store, health: health)
        instance = i
        return i
    }

    private let store: ProfileStore
    private let health: HealthWriter
    private var central: CBCentralManager!
    private var peripheral: CBPeripheral?
    private var chars: [UInt16: CBCharacteristic] = [:]
    private var session: ScaleSession?
    private var queue: [Action] = []
    private var busy = false
    private var pendingRead: UInt16?
    private var idleTimer: Timer?
    private var savedCount = 0
    private let idleSeconds: TimeInterval = 8

    private init(store: ProfileStore, health: HealthWriter) {
        self.store = store
        self.health = health
        super.init()
        central = CBCentralManager(delegate: self, queue: .main)
    }

    // MARK: - Public

    func sync() {
        guard central.state == .poweredOn else { status = .bluetoothOff; return }
        savedCount = 0
        prompt = nil
        status = .scanning
        central.scanForPeripherals(withServices: nil)
    }

    func cancel() {
        central.stopScan()
        if let p = peripheral { central.cancelPeripheralConnection(p) }
    }

    // MARK: - Action execution

    private func enqueue(_ actions: [Action]) {
        queue.append(contentsOf: actions)
        pump()
    }

    private func pump() {
        while !busy, !queue.isEmpty {
            run(queue.removeFirst())
        }
    }

    private func run(_ action: Action) {
        switch action {
        case let .enableNotifications(_, c):
            guard let ch = chars[c], let p = peripheral else { return }
            busy = true
            p.setNotifyValue(true, for: ch)
        case let .write(_, c, value):
            guard let ch = chars[c], let p = peripheral else { return }
            let withResponse = ch.properties.contains(.write)
            p.writeValue(value, for: ch, type: withResponse ? .withResponse : .withoutResponse)
            busy = withResponse
        case let .read(_, c):
            guard let ch = chars[c], let p = peripheral else { return }
            busy = true
            pendingRead = c
            p.readValue(for: ch)
        case let .linkEstablished(link):
            store.setLink(link)
        case .forgetLink:
            store.setLink(nil)
        case let .promptStepOn(first):
            prompt = first ? "Barfuß auf die Waage stellen (Referenzmessung)." : "Jetzt barfuß auf die Waage stellen."
            restartIdleTimer()
        case let .measurementReady(m):
            lastReading = m
            savedCount += 1
            Task { await health.save(m) }
        case let .batteryLevel(p):
            battery = Int(p)
        case let .stateChanged(s):
            status = .working(s)
        case let .error(e):
            status = .failed(Self.describe(e))
        case .disconnect:
            if let p = peripheral { central.cancelPeripheralConnection(p) }
        }
    }

    private func restartIdleTimer() {
        idleTimer?.invalidate()
        // Runs while waiting for the scale: a missing answer (registering/authorizing)
        // fails the session, silence while measuring ends it normally.
        guard let state = session?.state(), [.registering, .authorizing, .measuring].contains(state) else { return }
        idleTimer = Timer.scheduledTimer(withTimeInterval: idleSeconds, repeats: false) { [weak self] _ in
            Task { @MainActor in
                guard let self, let s = self.session else { return }
                self.enqueue(s.onIdleTimeout())
            }
        }
    }

    private static func describe(_ e: SessionError) -> String {
        switch e {
        case .linkRejected: return "Waage kennt dich nicht mehr (z. B. Batteriewechsel). Nochmal synchronisieren registriert neu."
        case .registrationFailed(.operationFailed): return "Alle Nutzerplätze der Waage sind belegt."
        case let .registrationFailed(r): return "Registrierung fehlgeschlagen: \(r)"
        case let .malformedPacket(c, d): return "Ungültiges Paket 0x\(String(c, radix: 16)): \(d)"
        case .timeout: return "Waage antwortet nicht. Waage antippen und nochmal synchronisieren."
        }
    }

    fileprivate static func short(_ uuid: CBUUID) -> UInt16? {
        let d = uuid.data
        switch d.count {
        case 2: return UInt16(d[0]) << 8 | UInt16(d[1])
        case 16: return UInt16(d[2]) << 8 | UInt16(d[3])
        default: return nil
        }
    }

    private func sessionReady() {
        let now = Date()
        let c = Calendar.current.dateComponents([.year, .month, .day, .hour, .minute, .second, .weekday], from: now)
        let ts = ScaleDateTime(year: UInt16(c.year!), month: UInt8(c.month!), day: UInt8(c.day!),
                               hour: UInt8(c.hour!), minute: UInt8(c.minute!), second: UInt8(c.second!))
        let weekday = UInt8((c.weekday! + 5) % 7 + 1) // Calendar: 1=Sun → BLE: 1=Mon … 7=Sun
        let s = ScaleSession.newBf500(profile: store.profile, link: store.link,
                                      newConsentCode: UInt16.random(in: 0...9999))
        session = s
        enqueue(s.onConnected(now: ts, dayOfWeek: weekday))
        restartIdleTimer()
    }
}

// MARK: - CBCentralManagerDelegate

extension ScaleController: CBCentralManagerDelegate {
    nonisolated func centralManagerDidUpdateState(_ central: CBCentralManager) {
        MainActor.assumeIsolated {
            if central.state != .poweredOn { status = .bluetoothOff } else if status == .bluetoothOff { status = .idle }
        }
    }

    nonisolated func centralManager(_ central: CBCentralManager, didDiscover p: CBPeripheral,
                                    advertisementData: [String: Any], rssi: NSNumber) {
        let name = (advertisementData[CBAdvertisementDataLocalNameKey] as? String) ?? p.name ?? ""
        guard isSupportedScale(name: name) else { return }
        MainActor.assumeIsolated {
            central.stopScan()
            peripheral = p
            p.delegate = self
            status = .connecting
            central.connect(p)
        }
    }

    nonisolated func centralManager(_ central: CBCentralManager, didConnect p: CBPeripheral) {
        let services = bf500Services().map { CBUUID(string: uuidString(uuid16: $0)) }
        p.discoverServices(services)
    }

    nonisolated func centralManager(_ central: CBCentralManager, didFailToConnect p: CBPeripheral, error: Error?) {
        MainActor.assumeIsolated { status = .failed(error?.localizedDescription ?? "Verbindung fehlgeschlagen") }
    }

    nonisolated func centralManager(_ central: CBCentralManager, didDisconnectPeripheral p: CBPeripheral, error: Error?) {
        MainActor.assumeIsolated {
            idleTimer?.invalidate()
            if let s = session { enqueue(s.onDisconnected()) }
            if case .failed = status {} else { status = .done(savedCount) }
            session = nil
            peripheral = nil
            chars = [:]
            queue = []
            busy = false
            pendingRead = nil
        }
    }
}

// MARK: - CBPeripheralDelegate

extension ScaleController: CBPeripheralDelegate {
    nonisolated func peripheral(_ p: CBPeripheral, didDiscoverServices error: Error?) {
        for s in p.services ?? [] { p.discoverCharacteristics(nil, for: s) }
    }

    nonisolated func peripheral(_ p: CBPeripheral, didDiscoverCharacteristicsFor service: CBService, error: Error?) {
        MainActor.assumeIsolated {
            for c in service.characteristics ?? [] {
                if let id = Self.short(c.uuid) { chars[id] = c }
            }
            let pending = (p.services ?? []).contains { $0.characteristics == nil }
            if !pending && session == nil { sessionReady() }
        }
    }

    nonisolated func peripheral(_ p: CBPeripheral, didUpdateNotificationStateFor c: CBCharacteristic, error: Error?) {
        MainActor.assumeIsolated { busy = false; pump() }
    }

    nonisolated func peripheral(_ p: CBPeripheral, didWriteValueFor c: CBCharacteristic, error: Error?) {
        MainActor.assumeIsolated { busy = false; pump() }
    }

    nonisolated func peripheral(_ p: CBPeripheral, didUpdateValueFor c: CBCharacteristic, error: Error?) {
        MainActor.assumeIsolated {
            if let id = Self.short(c.uuid), let data = c.value, let s = session {
                enqueue(s.onNotification(characteristic: id, data: data))
            }
            // A read completes via this callback too.
            if let id = Self.short(c.uuid), id == pendingRead { pendingRead = nil; busy = false }
            restartIdleTimer()
            pump()
        }
    }
}
