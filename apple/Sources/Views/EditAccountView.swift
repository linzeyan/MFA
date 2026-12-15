import SwiftUI

/// Renaming an account, giving it a note, and correcting the code settings
/// a site described wrongly.
///
/// The secret is deliberately not editable: a typo there turns a working
/// account into one that produces plausible-looking wrong codes, which is far
/// harder to diagnose than a missing account. Re-add it instead.
struct EditAccountView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss

    let account: AccountView
    @State private var issuer: String
    @State private var name: String
    @State private var note: String
    @State private var algorithm: String
    @State private var digits: Int
    @State private var period: Int
    @State private var groupId: String?

    init(account: AccountView) {
        self.account = account
        _issuer = State(initialValue: account.issuer ?? "")
        _name = State(initialValue: account.account)
        _note = State(initialValue: account.note ?? "")
        _algorithm = State(initialValue: account.algorithm)
        _digits = State(initialValue: Int(account.digits))
        _period = State(initialValue: Int(account.period))
        _groupId = State(initialValue: account.groupId)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Service", text: $issuer)
                    TextField("Account", text: $name)
                }
                if !model.groups.isEmpty {
                    Section {
                        GroupPicker(selection: $groupId)
                    }
                }
                Section {
                    TextField("Note", text: $note, axis: .vertical)
                } footer: {
                    Text("Notes are searchable. They are stored in the vault, encrypted like everything else.")
                }
                Section {
                    Picker("Algorithm", selection: $algorithm) {
                        ForEach(["SHA1", "SHA256", "SHA512"], id: \.self) { Text($0) }
                    }
                    Picker("Digits", selection: $digits) {
                        ForEach([6, 7, 8], id: \.self) { Text("\($0)") }
                    }
                    Picker("Changes every", selection: $period) {
                        ForEach(periods, id: \.self) { Text("\($0) seconds").tag($0) }
                    }
                } header: {
                    Text("Code")
                } footer: {
                    Text("Only change these if the codes here do not match what the site expects.")
                }
            }
            .formStyle(.grouped)
            .navigationTitle("Edit")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        model.rename(id: account.id,
                                     issuer: issuer.isEmpty ? nil : issuer,
                                     account: name)
                        model.setNote(id: account.id, note: note.isEmpty ? nil : note)
                        if algorithm != account.algorithm || digits != Int(account.digits)
                            || period != Int(account.period)
                        {
                            model.setTotp(id: account.id, algorithm: algorithm,
                                          digits: digits, period: period)
                        }
                        if groupId != account.groupId {
                            model.moveToGroup(id: account.id, groupId: groupId)
                        }
                        dismiss()
                    }
                }
            }
        }
    }

    private var periods: [Int] {
        Array(Set([30, 60, Int(account.period)])).sorted()
    }
}
