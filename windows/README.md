# MFA for Windows

WinUI 3 over the Rust core, reached through the JSON command bus on the C ABI.

> **None of this has been compiled.** It was written on a machine with no
> Windows SDK. Expect to fix things on the first build — a namespace, a WinUI
> API that moved, a packaging setting. The shape and the decisions are the
> useful part.

## Building

Needs the .NET 10 SDK.

```powershell
# 1. The core, as a DLL next to the executable.
rustup target add x86_64-pc-windows-msvc
cargo build -p mfa-ffi --release --features qr-image --target x86_64-pc-windows-msvc

# 2. The app.
cd windows
dotnet build MFA.sln -c Debug -p:Platform=x64
```

`MFA.csproj` copies `target\<triple>\release\mfa_ffi.dll` next to the output,
because `LibraryImport` looks the library up by name at the first call. Build
the core with `--features qr-image` or "read a QR code from a picture" fails
with an unknown-method error.

The `Assets\` logos are not in the repository; see `MFA\Assets\README.md`. The
unpackaged build does not need them.

## Why a JSON bus and not generated bindings

UniFFI, which generates the Swift and Kotlin bindings, has no first-party C#
generator. A third-party one exists, but it has to track UniFFI's internal ABI,
and a mismatch there surfaces as memory corruption rather than a compile error.

So Windows goes through two exported functions carrying JSON
(`crates/mfa-ffi/src/capi.rs`), wrapped once in `Core/VaultHandle.cs` to give
the rest of the app a typed face. The whole bridge is reviewable in one
sitting, and `Core/MfaCore.cs` is the only file that touches a pointer.

Byte arrays travel as Base64, which is what `JsonSerializer` does with
`byte[]` by default, so there is no converter to get wrong. Both directions are
pinned by tests on the Rust side.

## Layout

| Path | What |
|---|---|
| `Core/` | The bridge: P/Invoke, the typed handle, the records |
| `Platform/` | DPAPI secrets, the vault file, Windows Hello, the clipboard |
| `Sync/` | The providers and the round that drives them |
| `Views/` | The pages and dialogs |
| `AppModel.cs` | The one piece of state; owns the only `VaultHandle` |

Every change goes through `AppModel.Mutate`, which seals the vault and writes
it. That is what stops a code path from leaving a change in memory only.

## Decisions worth knowing

**DPAPI is not hardware-backed, and the README should say so rather than imply
parity.** On Apple the key is in the Keychain and on Android in the Keystore,
both backed by hardware that will not export a key. Windows has no equivalent
available to an unprivileged desktop app, so the key is protected with DPAPI
for the current user: another Windows account cannot unprotect it, and a copied
profile is useless, but anything running as the signed-in user can. On Windows,
therefore, the lock is what stands between a signed-in session and the codes,
and the vault is as safe as the Windows account. That is a real difference in
the security model, not a detail.

**The lock is `UserConsentVerifier`** — Windows Hello's face, fingerprint or
PIN, ending at the account password. There is no PIN of our own behind it: it
was dropped from the product (spec §4) on the same argument for all three
platforms; see `apple/README.md`.

**The copied code is kept out of clipboard history and out of cloud roaming.**
Without that, Windows would keep the code after we cleared it and sync it to
the user's other machines — which is exactly what spec §4 is trying to prevent.
Clearing itself is a timer, so Settings says "while MFA is still running"
rather than promising more.

**One timer for the window, not one per row.** The list is a pure function of
the vault and the time, so the window re-reads it once a second and the
countdown rings cannot drift away from the codes they describe.

**No camera flow.** A webcam pointed at a screen is worse than reading the
picture, and it would mean asking for the webcam capability. QR codes come from
an image file through the core's decoder.

## Passkeys: stored and synced, not yet offered

The vault on Windows holds and syncs passkeys like any other device — the core
does that, and `mfa_call` carries the whole surface (`passkeys`,
`passkeys_for`, `create_passkey`, `sign_passkey`, `delete_passkey`). What is
missing is the part that makes them usable: nothing on Windows asks us to sign.

**This app still has to hold the credential key**, the one the passkey private
keys are sealed under, even though it cannot use a passkey. It can be the
device that *starts* a sync set, and the set's key file carries both keys; a
phone joining a Windows-started set would otherwise have nothing to seal
passkeys under. `AppModel.EnsureCredentialKey` mints one on every vault open,
and `CreateSyncSet`/`JoinSyncSetAsync` reseal with `AdoptCredentialKey` before
replacing what is stored.

Note that on Windows this separation buys nothing on its own: DPAPI has no
user-presence option, so the credential key is reachable under exactly the
conditions the data key is. It is held here to keep the sync set consistent,
not to raise the bar on this platform.

**Why this is a bigger job than the other two platforms.** Apple and Android
both have a documented, app-level extension point — an
`ASCredentialProviderExtension` and a `CredentialProviderService` — that a
sandboxed app implements and the user switches on in Settings. Windows 11's
equivalent is the **plugin authenticator** model (24H2 and later), and it is
not shaped like them:

- It is a **COM server**, registered in the registry, implementing
  `IPluginAuthenticator` from the Windows App SDK. Not a WinUI page and not a
  packaged extension — a separate out-of-process component with its own
  lifetime, which WinUI 3 has no scaffolding for.
- Registration goes through `WebAuthn`'s plugin APIs, which arrived in
  **Windows App SDK 1.6/1.7 and Windows 11 24H2**. Both of those are newer
  than this app's floor, so supporting it means either raising the floor or
  carrying a second code path.
- The credential store has to be reachable from that COM server, which on
  Windows means the vault cannot stay in the app's own packaged-app local
  folder behind DPAPI scoped to the app identity. That is the same problem the
  Apple app group solved, with none of the same tools.

**What it does *not* need.** No new core work, no new FFI, no format change.
The three decisions that make passkeys syncable — signature counter always
zero, random credential ids, no deduplication — were made in the core and
hold on every platform. When this is implemented, the Windows side is
plumbing: receive a request, call `sign_passkey`, hand back the bytes.

**What the user sees meanwhile.** Passkeys created on a phone or a Mac arrive
here, are listed, and can be deleted. They cannot be used to sign in *on this
machine*. That is a real limitation and the Settings page should say so rather
than leave a list that silently does nothing — see "What is not done".

## What is not done

- **The passkey list is not in the UI.** The FFI calls are reachable; no page
  calls them, and nothing tells the user that passkeys sync here but cannot be
  used here yet. That sentence is the minimum, and it is missing.
- **No plugin authenticator**, so Windows never offers an MFA passkey. See
  above for what that would take.
- **No tests.** The parts worth testing are DPAPI round-tripping and the sync
  providers; both want a Windows runner.
- **No QR image is drawn** for "move this account elsewhere" — the dialog shows
  the `otpauth://` link instead. The core can read a QR code but not draw one;
  drawing one needs a Windows encoder or a small addition to the core.
- No drag-to-reorder: `Reorder` is on the model but the list has no drag
  handle.
- No migration screen. `ImportMigration` is wired up and a migration QR in a
  picture is handled, but there is no step-by-step "scan code 2 of 3" flow as
  there is on mobile.
- The `otpauth` protocol handler is declared in the manifest but
  `OnLaunched` does not read the activation arguments yet.
- No app icon, no localisation, no MSIX signing, no installer.
