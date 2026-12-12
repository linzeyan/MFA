#if DEBUG
import Foundation

enum StoreDemo {
    static var screen: String? { UserDefaults.standard.string(forKey: "store-demo") }

    static let uris = [
        "otpauth://totp/Northwind%20Bank:ricky?secret=JBSWY3DPEHPK3PXP&issuer=Northwind%20Bank",
        "otpauth://totp/Contoso%20Mail:ricky@contoso.example?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Contoso%20Mail",
        "otpauth://totp/GitForge:ricky-lin?secret=MFRGGZDFMZTWQ2LKNNWG23TPOBYXE43U&issuer=GitForge",
        "otpauth://totp/Fabrikam%20Cloud:ops@fabrikam.example?secret=KRUGKIDROVUWG2ZAMJZG653OEBTG66BA&issuer=Fabrikam%20Cloud",
        "otpauth://totp/Tailspin%20Travel:ricky?secret=ONSWG4TFOQQGC3TEEBZWK3TFORZQ&issuer=Tailspin%20Travel",
        "otpauth://totp/Home%20NAS:admin?secret=NBSWY3DPFQQHO33SNRSCC2LTEBQW4ZBA&issuer=Home%20NAS",
    ]
}
#endif
