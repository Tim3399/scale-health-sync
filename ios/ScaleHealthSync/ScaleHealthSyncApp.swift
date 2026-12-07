import SwiftUI

@main
struct ScaleHealthSyncApp: App {
    @StateObject private var store = ProfileStore()
    @StateObject private var health = HealthWriter()

    var body: some Scene {
        WindowGroup {
            ContentView()
                .environmentObject(store)
                .environmentObject(health)
                .environmentObject(ScaleController.shared(store: store, health: health))
        }
    }
}
