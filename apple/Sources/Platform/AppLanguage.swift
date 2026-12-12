import Foundation
import SwiftUI

enum AppLanguage: String, CaseIterable, Identifiable {
    case system
    case english = "en"
    case traditionalChinese = "zh-Hant"

    var id: String { rawValue }

    static let defaultsKey = "appLanguage"

    static var defaults: UserDefaults {
        UserDefaults(suiteName: SharedContainer.appGroup) ?? .standard
    }

    static var current: AppLanguage {
        AppLanguage(rawValue: defaults.string(forKey: defaultsKey) ?? "") ?? .system
    }

    func applyToSystemStrings() {
        if self == .system {
            UserDefaults.standard.removeObject(forKey: "AppleLanguages")
        } else {
            UserDefaults.standard.set([rawValue], forKey: "AppleLanguages")
        }
    }

    var locale: Locale? {
        self == .system ? nil : Locale(identifier: rawValue)
    }
}

extension View {
    func appLanguage() -> some View {
        modifier(AppLanguageModifier())
    }
}

private struct AppLanguageModifier: ViewModifier {
    @AppStorage(AppLanguage.defaultsKey, store: AppLanguage.defaults)
    private var language = AppLanguage.system

    func body(content: Content) -> some View {
        content
            .environment(\.locale, language.locale ?? .autoupdatingCurrent)
    }
}

func localized(_ resource: LocalizedStringResource) -> String {
    var resource = resource
    if let locale = AppLanguage.current.locale {
        resource.locale = locale
    }
    return String(localized: resource)
}
