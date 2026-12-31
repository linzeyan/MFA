# mfa-ffi

Makes `mfa-core` callable from the platform shells. Two surfaces over one
implementation:

| Surface | For | How |
|---|---|---|
| **UniFFI** | Swift (macOS, iOS), Kotlin (Android) | generated typed bindings — `make bindings` |
| **JSON over the C ABI** | Windows / C#, and anything else | two exported functions, `include/mfa_ffi.h` |

Both go through `VaultHandle`, so there is one set of rules and one place a bug
can live.

## Generating the bindings

```sh
make bindings          # bindings/swift/ and bindings/kotlin/
```

They are generated from the compiled library, so they cannot drift from it, and
they are gitignored: regenerate rather than edit.

For a packaged build:

```sh
./scripts/build-apple.sh   --release   # XCFramework + Swift, needs macOS + Xcode
./scripts/build-android.sh --release   # jniLibs + Kotlin, needs the NDK + cargo-ndk
```

Neither script has been run: they were written on a machine with no Xcode and
no NDK. Expect to fix a path or two on the first go.

## What the platform is responsible for

Everything the core deliberately does not do:

| Thing | Why it is yours |
|---|---|
| The data key, in the OS secure store | The security model rests on the OS holding it, not us |
| The credential key, in a *separate* secure-store item | Reaching it must be harder than reaching the data key, or the separation buys nothing — see Passkeys below |
| Reading and writing the vault file | Write atomically: temporary file, then rename |
| The clock | Every call takes `now_ms` or `now_secs`, so behaviour is reproducible and testable |
| Network calls for sync | You fetch the bytes, call `sync`, write back what it returns |
| Biometrics, camera, clipboard | Platform APIs; `mfa_core::platform` says what each has to guarantee |
| Everything about *who is asking* for a passkey | The origin check, the client data, the user's consent. Apple's OS checks the caller; Android's does not, so there the shell answers only the browsers on a list |

A session is the same shape everywhere:

1. Read the data key from the secure store, or `generateDataKey()` on first run
   — and store it **before** sealing a vault with it, or the file cannot be
   read again.
2. `VaultHandle.open(dataKey, file)`, or `.create(dataKey)` if there is no file.
3. Call methods. After anything that changes the vault, call `seal()` and write
   the bytes back.

### Passkeys

Seven methods, and they are called from two different places, which is the part
to get right:

| Method | Called by | Writes? |
|---|---|---|
| `passkeys()`, `deletePasskey()` | the app, for its own list | delete does |
| `passkeysFor(rpId:)` | the credential provider, to decide what to offer | no |
| `createPasskey(request:credentialKey:userVerified:nowMs:)` | the credential provider | **yes — seal and write before answering the relying party** |
| `signPasskey(credentialId:credentialKey:clientDataHash:userVerified:)` | the credential provider | no |

The credential provider is a separate process on Apple platforms and a
short-lived service on Android: it starts cold, answers one request and goes
away.

- **Only the two signing methods take the credential key, and that is the
  point.** `passkeysFor` can list a site's credentials with the data key alone,
  so the part of the provider that has no window to prompt in cannot sign. Keep
  the credential key in its own secure-store item and read it only after the
  user has been asked. `generateCredentialKey()` mints one; `newSetKeys()` and
  `unwrapSetKeys()` carry it alongside the sync key; and a device that joins a
  set with passkeys already on it calls `adoptCredentialKey(from:to:)` — then
  seals and writes **before** replacing the stored key, so a failed write
  changes nothing.
- **Seal and write after `createPasskey` before the response reaches the site.**
  It stores the public key the instant it sees the response, and a private key
  we never wrote is an account the user cannot get back into.
- **`signPasskey` changes nothing**, so there is nothing to write. That follows
  from the signature counter always being zero, and a core test asserts the
  document is byte-identical after signing — so if it ever stops holding, it
  fails there rather than in the field.
- **Pass the real `userVerified`,** not `true`. It travels to the relying party
  inside the authenticator data, and the site may be deciding whether to
  require a second factor on the strength of it.
- **`clientDataHash` must be exactly 32 bytes.** Anything else is refused
  rather than padded: it comes from the shell, so a wrong length is a bug in
  the shell, and signing over the wrong bytes produces a signature that fails
  at the site with nothing to go on.

## Swift

```swift
import MfaCore

let key = try secureStore.dataKey() ?? {
    let fresh = generateDataKey()
    try secureStore.store(fresh)          // before sealing, not after
    return fresh
}()

let vault = try vaultFile.map { try VaultHandle.open(dataKey: key, file: $0) }
         ?? VaultHandle.create(dataKey: key)

// Adding a scanned QR code, having asked first if it is already there.
if try vault.duplicateOfUri(uri: scanned) == nil {
    _ = try vault.addUri(uri: scanned, nowMs: Int64(Date().timeIntervalSince1970 * 1000))
    try write(vault.seal())
}

// The list, re-read each second; `code` and `remainingSecs` are for the
// moment you asked about.
for account in try vault.accounts(nowSecs: UInt64(Date().timeIntervalSince1970)) {
    print(account.displayName, account.code, account.remainingSecs)
}
```

Errors arrive as `MfaError.Failed(kind:detail:)`. Branch on `kind` and show
`detail`: `.wrongPassword` means ask again, `.badFile` means do not.

The sentence field is `detail` rather than the obvious `message` for Kotlin's
sake: a UniFFI error becomes a `Throwable` subclass, which already has a
`message`, and a field of that name generates Kotlin that does not compile.
`src/error.rs` has the error the compiler gives. On the JSON bus it is still
`"message"` — that name is a wire contract.

## Kotlin

```kotlin
import com.zeyanlin.mfa.core.*

val vault = file?.let { VaultHandle.open(key, it) } ?: VaultHandle.create(key)
vault.addUri(scanned, System.currentTimeMillis())
write(vault.seal())

vault.accounts(System.currentTimeMillis() / 1000).forEach { account ->
    render(account.displayName, account.code, account.remainingSecs)
}
```

Add JNA with the `aar` artifact, or the bindings will not find the library:

```kotlin
implementation("net.java.dev.jna:jna:5.19.1@aar")
```

## Windows / C#

Two `DllImport`s and a JSON round trip. The method names, parameters and
results are the same ones, in `snake_case`; `src/capi.rs` documents them.

```csharp
internal static partial class Mfa
{
    [LibraryImport("mfa_ffi", StringMarshalling = StringMarshalling.Utf8)]
    private static partial IntPtr mfa_call(string requestJson);

    [LibraryImport("mfa_ffi")]
    private static partial void mfa_string_free(IntPtr responseJson);

    public static JsonDocument Call(string requestJson)
    {
        var handle = mfa_call(requestJson);
        try
        {
            var text = Marshal.PtrToStringUTF8(handle)!;
            return JsonDocument.Parse(text);
        }
        finally
        {
            mfa_string_free(handle);   // the caller always owns the result
        }
    }
}
```

```csharp
// {"ok": {"handle": 1}}
var opened = Mfa.Call("""{"method":"create","params":{"data_key":"Aq8…"}}""");

// {"ok": [{"id":"…","display_name":"Example (alice)","code":"123456", …}]}
var list = Mfa.Call($"""{{"method":"accounts","handle":1,"params":{{"now_secs":{now}}}}}""");
```

An open vault is a `handle`, an opaque integer; call `close` when the UI is
done with it. A failure comes back as
`{"error": {"kind": "WrongPassword", "message": "…"}}` — the same kinds Swift
and Kotlin get.

Byte arrays are Base64 strings, which is what a C# `byte[]` serialises to by
default — so `JsonSerializer` needs no converter for them. A JSON array of
numbers is accepted on input too, for a hand-written client that sends the
obvious thing. Both directions are pinned by tests, because it is a wire
contract with a client we cannot see.

The passkey methods are reachable here too, and the Windows app can store, sync
and delete passkeys with them today. What is missing is the other half — nothing
on Windows asks us to sign, because that needs a Windows 11 24H2 plugin
authenticator (a COM server, not an app extension). `windows/README.md` has the
assessment. No core or FFI work is needed when that happens.

### Why not generated C# bindings

UniFFI has no first-party C# generator. A third-party one exists, but it has to
track UniFFI's internal ABI, and a mismatch there is the kind of bug that shows
up as memory corruption rather than a compile error. Two hand-written functions
carrying JSON cannot fail that way, and the whole surface is reviewable in one
sitting.

## Tests

```sh
cargo test -p mfa-ffi --all-features
```

`tests/session.rs` drives the same functions the generated bindings call, so
what passes there is what the shells see; the only thing not covered is the
generated glue itself. `tests/capi.rs` covers the JSON bus, including the
pointer path a C caller takes and what happens on a null pointer, a double
close and bad parameters.
