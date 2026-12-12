import SwiftUI

/// The lock screen.
///
/// The gate is the OS's own: Face ID, Touch ID, or the device passcode, and
/// nothing of ours behind it — see `Biometrics` for why. On a device with
/// neither, the app cannot lock at all and says so rather than pretending.
struct LockView: View {
    @EnvironmentObject private var model: AppModel
    @State private var isWorking = false

    var body: some View {
        VStack(spacing: 20) {
            Image(systemName: icon)
                .font(.system(size: 48))
                .foregroundStyle(.tint)

            Text("MFA is locked").font(.title2.weight(.semibold))

            Button {
                Task {
                    isWorking = true
                    await model.unlock()
                    isWorking = false
                }
            } label: {
                if isWorking {
                    ProgressView()
                } else {
                    Text(buttonTitle)
                }
            }
            .buttonStyle(.borderedProminent)
            .disabled(isWorking)
        }
        .padding(32)
        // Prompt straight away: making the user tap first is a step for
        // nothing, and cancelling still leaves the button.
        .task { await model.unlock() }
    }

    private var icon: String {
        switch model.lockCapability {
        case let .biometrics(name): name == "Face ID" ? "faceid" : "touchid"
        case .passcodeOnly: "lock"
        case .none: "lock.open"
        }
    }

    private var buttonTitle: String {
        switch model.lockCapability {
        case let .biometrics(name): localized("Unlock with \(name)")
        case .passcodeOnly: localized("Unlock")
        case .none: localized("Open")
        }
    }
}
