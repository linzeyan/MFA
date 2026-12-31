# MFA for macOS and iOS

SwiftUI, one codebase for both. The core is Rust, reached through the generated
Swift bindings.

> **All four targets compile, with no warnings, and the conformance suite
> passes (Xcode 27.2, macOS 26).** Nothing here has been *run* on a device, and
> no Keychain, biometric, camera or AutoFill behaviour has been observed — that
> is still step 0 (`spike/README.md`). A build is not a working app, and the
> credential provider is the part where that gap is widest: it has never been
> enabled, never been asked for a passkey, and no website has ever seen a
> signature from it.

## Building

```sh
# 1. The core, as an XCFramework plus the Swift bindings.
./scripts/build-apple.sh --release

# 2. The project. A .pbxproj is a blob nobody can review, so it is generated.
brew install xcodegen
cd apple && xcodegen generate && open MFA.xcodeproj
```

The XCFramework's simulator slice carries both arm64 and x86_64. Xcode builds a
simulator target for every architecture the Mac can run, so an arm64-only
simulator library fails to link even on Apple silicon.

Five targets: `MFA-iOS`, `MFA-macOS`, a `CredentialProvider-*` app extension
embedded in each, and `MFAConformance` — the last one compiles only the Sync
sources that need no XCFramework, so it runs on a bare checkout:

```sh
cd apple && xcodebuild test -scheme MFAConformance -destination 'platform=macOS'
```

The two apps share everything in
`Sources/{App,Platform,Sync,Views}` and differing only in `Sources/iOS` and
`Sources/macOS`.

The generated `MfaCore.swift` is compiled **into the app target** rather than
imported as a module. UniFFI emits its error enum without `public`, so from a
separate module `MfaError` would be invisible and nothing could read a
failure's kind.

## Layout

| Path | What |
|---|---|
| `Sources/App` | `MFAApp`, `AppModel`, and the lock settings mirror |
| `Sources/Platform` | Keychain, biometrics, the vault file, the clipboard |
| `Sources/Sync` | The providers and the round that drives them |
| `Sources/Views` | Every screen |
| `Sources/iOS` | Camera scanner, app-switcher blanking |
| `Sources/macOS` | QR from an image file or a screen grab |
| `Sources/CredentialProvider` | The AutoFill extension: passkey registration and signing |

`AppModel` owns the only `VaultHandle` in the app, and every change goes through
its `mutate`, which seals and writes. That is what stops a code path from
leaving a change in memory only.

## Decisions worth knowing

**The app lock is the OS's, and there is nothing of ours behind it.** `LAContext`
with `.deviceOwnerAuthentication` — Face ID or Touch ID, falling back to the
device passcode, which the Secure Enclave rate-limits.

The spec used to ask for an app PIN as the biometric fallback. It was dropped
(spec §4), on the same argument for all three platforms: every one of them
already falls back to a device credential stronger than four digits checked
inside our own process. A PIN of ours could not have been the unlock fallback
even in principle — its verifier lived in the vault that the unlock exists to
open.

**The Keychain items have no access control list.** `WhenUnlockedThisDeviceOnly`
keeps them out of iCloud Keychain and out of device backups, so restoring a
backup onto a new phone does not bring the accounts with it — moving device goes
through the encrypted backup or a sync target, which ask for the password. But
no `SecAccessControl`: with `.biometryCurrentSet` a user who adds a fingerprint
loses their vault. `.userPresence` is still open — see
`docs/assessment-data-key-user-presence.md`, which measures what it would
actually cost and corrects the reason this used to give.

**Three keys, three jobs.**

| Item | Scope | What it opens |
|---|---|---|
| `vault-data-key` | this device only, never leaves the Keychain | the vault file |
| `sync-key` | the whole sync set | the files on the targets |
| `credential-key` | the whole sync set | the passkey private keys, inside the vault |

The last two are published together, once, wrapped in the user's backup
password, as `mfa-sync.key` on the targets. The credential key is separate from
the vault key so that reading the vault and signing with a passkey are two
different capabilities: `AppModel` mints one on every vault open, and
`SharedVault.credentialKey()` refuses rather than minting, because two
processes each minting on demand would make two different keys.

**The list is recomputed once a second**, from the core, with the current time
passed in. One timer for the whole screen, and a countdown ring that cannot
drift away from the code it is describing.

**The clipboard differs by platform, and the UI says so.** iOS hands the expiry
to the system, so a copied code disappears even if the app is killed. macOS has
no such facility, so it is a timer that checks nothing else has been copied
since — and Settings says "while MFA is still running" there rather than
promising more. iOS also keeps the code off Universal Clipboard; macOS does not.
`MFAPlatformTests` checks that on a simulator:
`xcodebuild test -scheme MFAPlatformTests -destination 'platform=iOS Simulator,name=…'`.

**Deleting an account asks twice** and says what the consequence is. It is the
one destructive action in the app that cannot be undone from the device itself.

## Passkeys and the credential provider

A passkey cannot be read off the screen and typed, so the extension *is* the
feature. The app can hold passkeys all day; without `CredentialProvider`
enabled, nothing will ever ask it to sign with one.

Three things have to line up, and getting any of them wrong fails quietly:

1. **The app group.** The extension is a separate process with its own
   container, so the vault file lives in the group container rather than in
   Application Support. iOS requires the `group.` prefix and sandboxed macOS
   requires the Team ID prefix — the two strings are *not* interchangeable, and
   the wrong one gives a `nil` container rather than an error. Both forms are
   in `SharedContainer`, selected with `#if os(macOS)`.
2. **The keychain access group.** `$(AppIdentifierPrefix)com.zeyanlin.mfa`,
   which is already the app's default group because the group name is the
   bundle id — so naming it explicitly moved nothing, it only lets the
   extension declare the same group and read the same item.
3. **`ASCredentialIdentityStore`.** The OS consults its own index to decide
   whether to wake us at all. `AppModel` republishes it on every vault open,
   because a passkey that arrived by sync while the app was closed is
   invisible until it does.

A vault with passkeys and an empty identity store is indistinguishable, from
the outside, from a vault with none. That is the failure to look for first.

**Listing and signing read different keys.** `prepareCredentialList` opens the
vault with the data key alone; only the two signing paths and registration ask
`SharedVault.credentialKey()`, and only after the biometric prompt. The reason
is Android's, not Apple's — see `crates/mfa-core/src/passkey.rs` — but the
extension follows the same rule so that one core invariant holds everywhere.

**The user has to turn the extension on** in Settings › General › AutoFill &
Passwords, and nothing in the app can do it for them. `PasskeyListView` says so
when the store reports disabled.

**Signing never writes.** The extension opens the vault, signs and exits — no
seal, no write — which is what makes it safe in a process the OS may tear down
the moment it answers. That holds only because the signature counter is always
zero; a core test asserts the document is byte-identical after signing, so if
that ever changes, it fails there rather than here.

**Registration writes before answering.** The relying party stores the public
key the instant it sees the response, so `SharedVault.mutate` seals and writes
first. A private key we never saved is an account the user cannot get back
into.

**The extension refuses to create a vault.** A site asking to register a
passkey before the user has ever opened MFA is sent to the app instead. Making
a vault from inside an extension would make one with no lock settings and no
sync, behind the user's back.

## What is not done

- No app icon or asset catalog. Add `Resources/Assets.xcassets` and a
  `project.yml` entry.
- No localisation: the strings are inline English. They are written to be
  translated, not to stay like that.
- No Apple Watch, no widgets, no App Intents — out of scope for v1 (spec §1).
- `ScreenQR.captureScreenArea` is written but not wired to a menu item.
- The macOS target has no menu bar extra. A code you reach from the menu bar
  would suit this app, but it is not in v1.
