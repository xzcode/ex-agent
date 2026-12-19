import SwiftUI

@main
struct EXAgentMobileApp: App {
    @StateObject private var connections = ConnectionStore()

    var body: some Scene {
        WindowGroup {
            RootView(store: connections)
                .tint(Color(red: 0.41, green: 0.33, blue: 0.85))
        }
    }
}
