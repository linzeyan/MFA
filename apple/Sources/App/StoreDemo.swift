#if DEBUG
import Foundation

enum StoreDemo {
    static var screen: String? { UserDefaults.standard.string(forKey: "store-demo") }

    static var uris: [String] { screen == "groups-stress" ? stressUris : storeUris }

    private static let storeUris = [
        "otpauth://totp/Northwind%20Bank:ricky?secret=JBSWY3DPEHPK3PXP&issuer=Northwind%20Bank",
        "otpauth://totp/Contoso%20Mail:ricky@contoso.example?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Contoso%20Mail",
        "otpauth://totp/GitForge:ricky-lin?secret=MFRGGZDFMZTWQ2LKNNWG23TPOBYXE43U&issuer=GitForge",
        "otpauth://totp/Fabrikam%20Cloud:ops@fabrikam.example?secret=KRUGKIDROVUWG2ZAMJZG653OEBTG66BA&issuer=Fabrikam%20Cloud",
        "otpauth://totp/Tailspin%20Travel:ricky?secret=ONSWG4TFOQQGC3TEEBZWK3TFORZQ&issuer=Tailspin%20Travel",
        "otpauth://totp/Home%20NAS:admin?secret=NBSWY3DPFQQHO33SNRSCC2LTEBQW4ZBA&issuer=Home%20NAS",
    ]

    /// Only for the `groups` screens; the store screenshots stay ungrouped.
    /// Members are indices into `uris`.
    static var groups: [(name: String, members: [Int])] {
        screen == "groups-stress" ? stressGroups : storeGroups
    }

    private static let storeGroups: [(name: String, members: [Int])] = [
        ("Work", [2, 3]),
        ("Home", [4, 5]),
        ("Old jobs", []),
    ]
    static let collapsedGroup = "Home"

    /// 500 accounts, 100 ungrouped and 40 in each of 10 groups.
    private static let stressUris = (0..<500).map {
        "otpauth://totp/Service\($0):user\($0)@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Service\($0)"
    }

    private static let stressGroups = (0..<10).map { group in
        (name: "Group \(group)", members: Array((100 + group * 40)..<(140 + group * 40)))
    }
}
#endif
