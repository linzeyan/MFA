# MFA for Android

Jetpack Compose over the Rust core, reached through the generated Kotlin
bindings.

> **This has run on an emulator, never on a phone.** The lists, groups, the app
> lock with a device PIN and a release build have been seen working on API 37
> (December 2026). A fingerprint or face, the camera and the Credential Manager
> have not. Those are two different claims and this file keeps them apart.
>
> The first compile found two real things, neither of which a careful reading
> would have caught: the core's error type carried a field named `message`,
> which cannot exist on a Kotlin `Throwable` subclass, and the conformance
> suite's header assertions were vacuous because it looked headers up
> case-sensitively. Both are fixed; both are the argument for compiling.

## Building

```sh
# 1. The core, as JNI libraries plus the Kotlin bindings.
cargo install cargo-ndk            # once
./scripts/build-android.sh --release

# 2. The app.
cd android && ./gradlew assembleDebug
```

`app/build.gradle.kts` points `jniLibs` and the Kotlin source set at
`../../build/android/`, which is where that script writes. Run step 1 first:
with `build/android/kotlin/` empty, every reference to `com.zeyanlin.mfa.core`
is unresolved and the hundred errors that follow all say "Unresolved reference
'core'" rather than anything about the missing step.

The Gradle wrapper is checked in, so `./gradlew` needs no Gradle installed —
only a JDK (17 or newer; the owner's Mac uses Temurin 21 through mise).

`make test-android` runs the unit tests, after step 1. They open real vaults
with the real core, so it builds that core for this machine first.

**Before each release, run `make browsers`** and read the diff: it fetches the
list of browsers that may ask for a passkey (see below). A browser that is
missing from it, or signed with a new key, is refused.

JNA has to be the `@aar` artifact. The plain jar carries no Android native
libraries and the bindings then fail to load on first call, with an error that
does not mention JNA.

## Layout

| Path | What |
|---|---|
| `platform/` | Keystore, the vault file, biometrics, clipboard, QR analyser |
| `sync/` | The providers and the round that drives them |
| `ui/` | The view model and every screen |
| `passkey/` | The Credential Manager provider, API 34 and up |

`AppViewModel` owns the only `VaultHandle` in the app, and every change goes
through its `mutate`, which seals and writes. That is what stops a code path
from leaving a change in memory only.

## Decisions worth knowing

**The Keystore wrapping key is not bound to authentication.** It sounds
stronger and is a trap: `setUserAuthenticationRequired(true)` brings
`setInvalidatedByBiometricEnrollment` with it, so a user who adds a fingerprint
destroys the key and every account in the vault with it. Instead a plain,
non-exportable AES key wraps the core's keys, and the gate is `BiometricPrompt`
with `BIOMETRIC_STRONG or DEVICE_CREDENTIAL` — which already falls back to the
device PIN, pattern or password, and the system rate-limits those.

There is no PIN of our own behind it. It was dropped from the product (spec
§4) on the same argument for all three platforms; see `apple/README.md`.

**`FLAG_SECURE` is set for the whole activity**, not toggled. It keeps the codes
out of the recent-apps thumbnail, out of screenshots and out of screen
recordings (spec §4); toggling it races the system's own snapshot.

**ZXing, not ML Kit.** ML Kit's barcode scanner pulls in Play Services. This app
does not talk to Google, and a QR decoder is not worth making it start. The
analyser reads only the luminance plane, inside one method, and keeps no frame.

**Backup and device transfer are off** in both the manifest and
`data_extraction_rules.xml`. The vault key cannot leave the Keystore, so a
transferred vault file would be unreadable anyway; excluding it keeps the
ciphertext from travelling for no benefit. Moving device goes through the
encrypted backup file or a sync target.

**`otpauth://` links open the app, and add nothing by themselves.** Any web page
or app can open one, with a service name the user already trusts, so the app
shows the service and the account name and waits for "Add". A link that arrives
while the app is locked waits until the vault is open rather than being dropped.

**One ticker, not one per row.** The list is recomputed once a second from the
core with the time passed in, so the countdown ring cannot drift away from the
code it is describing.

## Passkeys and the Credential Manager

A passkey cannot be read off the screen and typed, so
`passkey/MfaCredentialProviderService` *is* the feature. Without it the vault
can hold passkeys all day and nothing will ever ask it to sign with one.

**API 34 (Android 14) and up, and there is no shim.** The Credential Manager
provider API does not exist below it. `minSdk` stays at 29 because everything
else here works there; on an older device the system simply never binds the
service, the app behaves exactly as it did, and `PasskeyScreen` says why —
rather than showing an empty list that silently does nothing.

**This is much simpler than the Apple side**, for one reason: the service runs
in the app's own process and UID, so the vault file and the Keystore-wrapped
key are reached the ordinary way. There is no app group and no shared keychain
to get wrong.

**The service answers nothing itself.** Both callbacks hand the system entries
carrying a `PendingIntent` into `PasskeyActivity`, which is where the user is
asked and where the signing happens. That split is the API's, and it is right:
the system draws the chooser, and a provider cannot show a prompt from inside a
service callback.

**That split is also why the passkey private keys have a key of their own.**
`onBeginGetCredentialRequest` has no window, so it has to read the vault
unprompted to list which passkeys a site can use — and listing must not imply
being able to sign. So the service reads `dataKey()` and nothing else, and
`credentialKey()` is read only in `PasskeyActivity`, after the prompt. The core
side is `mfa_core::passkey::CredentialKey`; the key is shared by the sync set
and travels in `mfa-sync.key`. `AppViewModel` mints one on every vault open and
the provider never does: two paths each minting on demand would make two
different keys, and the passkeys sealed under the losing one would not open.

Three details that fail quietly if wrong:

- **`FLAG_MUTABLE` on the PendingIntent**, which is required rather than
  optional: the system writes the request into the intent before launching it,
  and an immutable one arrives empty.
- **A distinct request code per credential.** Two PendingIntents that differ
  only in their extras and share a request code *are the same PendingIntent*,
  so two accounts at one site would collapse into one entry that always signs
  with the first.
- **Base64URL without padding** in the WebAuthn JSON handed back. Standard
  Base64 parses as "not a credential" at the relying party, with nothing in the
  error to say why.

**`android:permission` is what makes the service safe to export.** Only the
system holds `BIND_CREDENTIAL_PROVIDER_SERVICE`. Exported without it, any app
on the device could bind it and ask us to sign.

**Nobody but us checks who is asking.** Any app can name any site and hand over
a hash of its own; on Apple platforms the OS refuses such a caller, on Android it
does not. So before the prompt `PasskeyActivity` calls
`CallingAppInfo.getOrigin` with `assets/privileged-apps.json`, Google's list of
browsers and their certificates, and answers nobody else. `isOriginPopulated()`
is no substitute: any app can hold the permission to set an origin. The origin
is not compared with the site, because a browser may allow a related one
(Related Origin Requests). The prompt names the site stored with the passkey,
and a request for another site is refused. Native apps are not answered at all.

**Signing never writes**; registration writes before answering. Same reasoning
as on Apple: the counter is always zero so an assertion changes nothing, and
the relying party has the public key the instant it sees a registration
response.

## What is not done

- **The passkey provider has never run.** It compiles, and that is all: never
  enabled in Settings, never bound by the system, no site has seen a signature
  from it. The only phone here is API 31, which cannot bind the service at all
  — exercising this needs an Android 14 device or emulator.
- **No instrumentation tests.** The unit tests run under Robolectric on the
  JVM, with a Keystore in memory and a prompt that always succeeds. The real
  Keystore and the real biometric prompt cannot be tested that way, and they are
  exactly the parts the security model rests on.
- No signing config, no release keystore.
- The launcher icon is a placeholder vector.
- No Wear OS, no widget, no quick-settings tile — out of scope for v1 (spec §1).
- Drag-to-reorder is not wired up on Android: `reorder` is there on the view
  model, but the list does not have a drag handle yet.
