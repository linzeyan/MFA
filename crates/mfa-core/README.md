# mfa-core

The platform-independent core: everything the app does that is not drawing or
talking to an OS.

Nothing here performs I/O, reads a clock or touches the network. Time arrives
as seconds or milliseconds since the Unix epoch, and files arrive as byte
slices. That is what makes the RFC vectors and the merge rule testable on Linux
CI, and what keeps behaviour identical on all four platforms.

## What is here

| Module | Responsibility |
|---|---|
| `totp` | RFC 4226 dynamic truncation over SHA1/SHA256/SHA512, 6-8 digits, and the countdown arithmetic the list UI needs |
| `secret` | The shared secret: wiped on drop, redacted in `Debug`, compared in constant time, Base32 on the wire |
| `uri` | `otpauth://` parsing and generation |
| `migration` | `otpauth-migration://` imports, including multi-QR exports |
| `protobuf` | The sliver of protobuf `migration` needs, so `protoc` stays out of four platform builds |
| `vault` | The account document, its passkeys, their tombstones, and the merge rule |
| `passkey` | WebAuthn credentials: the P-256 key, the authenticator data, ES256 signing |
| `cbor` | Just enough CBOR to *write* what WebAuthn asks for — see below |
| `crypto` | XChaCha20-Poly1305 and Argon2id |
| `container` | The file envelope shared by the vault, backup and sync files |
| `backup` | Password-protected export and import |
| `sync` | Read-merge-write against every enabled sync target, in one round |
| `qr` | Decoding a QR code from an image or screen grab (feature `qr-image`) |
| `platform` | The traits each platform shell must implement — and the step-0 spike must prove |

## Decisions worth knowing before reading the code

**The vault is mergeable from v1.** Every entry carries a UUID, a modification
time and a tombstone flag, and `Vault::merge` is commutative and idempotent:
`merge(a, b)` and `merge(b, a)` produce byte-identical documents, and merging
twice changes nothing. Later modification wins; an exact tie goes to the
tombstone, because resurrecting a deleted account is worse than losing an edit.
`tests/merge.rs` pins all of this down, including three devices merging in
different orders.

**The vault keeps one canonical order.** `entries` is sorted by id, so a
document that has been through a save, a backup or a merge compares equal to
the one it came from, and two devices holding the same accounts write
byte-identical files. Display order is separate: see `Vault::visible`.

**File headers are authenticated.** The magic, the format version and the
recorded Argon2id cost are all part of the AEAD's associated data. A vault file
cannot be passed off as a backup, and an attacker who can edit the file cannot
talk a client into deriving the key with cheap parameters and then brute-force
the password offline. `tests/backup.rs` proves the cost cannot be weakened.

**Several sync targets can be live at once.** A cloud folder, a GitHub repo, a
GitLab repo and a self-hosted server are all one trait — a file with a revision
— and they differ only in how bytes move. The local vault is the hub:
`sync::reconcile_all` absorbs every readable copy, dedupes once for the whole
round, and writes back only to the targets that are behind. A target whose file
cannot be opened is reported and never written over: it may belong to another
sync set. This works only because the merge rule is commutative and idempotent,
which is why that property has tests of its own.

**Sync needs its own key.** The local vault's data key lives in the device's
secure store and never leaves it, so it cannot be the key for a file other
devices read. A sync set therefore has a random sync key of its own, published
once in a key file wrapped with the user's sync password; after that an
ordinary sync costs no key derivation. See the module docs in `sync.rs`.

**The passkey private keys have a third key.** They sit inside the vault
document sealed under a *credential key*, which travels in the same key file as
the sync key. The reason is a platform one: Android's
`onBeginGetCredentialRequest` has no window to prompt in, so it must be able to
read the vault to list which passkeys a site can use — and listing must not
imply being able to sign. Everything else about a passkey record stays
plaintext, because the merge rule has to read it. `vault::adopt_credential_key`
reseals, all-or-nothing, when a device with passkeys joins a set that already
has a key. See `passkey::CredentialKey`.

**Importing a backup brings accounts, groups and passkeys, not settings.** The
file may be somebody else's, and its settings say whether the app locks and
where the vault syncs to. Only a new, empty vault takes them: that is a restore.
Sync between the user's own devices still merges settings.

**Import never half-applies.** `backup::import_into` decrypts and parses the
whole file before touching the target vault, so a wrong password or a truncated
file leaves existing data exactly as it was — a spec §5 requirement that is
easier to make true by construction than by care.

**Fixtures come from elsewhere.** The migration payloads, the expected TOTP
codes and the whole of the passkey crypto are generated by independent Python
scripts in `../../tools/`, written from the published specifications. A fixture
produced by the code under test proves nothing.

For passkeys that independence buys something specific. Verifying one of our
signatures with our own public key passes whatever order we signed the
authenticator data and the client data hash in — and signing them the wrong way
round is the classic way to fail this silently. `tools/passkey_ref.py`
implements P-256, RFC 6979, CBOR and WebAuthn §6 from scratch and self-tests
against RFC 6979 Appendix A.2.5 before emitting anything, and the Rust tests
compare bytes. Deterministic nonces are what make a byte comparison possible at
all.

**Passkeys need nothing added to the merge rule, and that is a design
consequence rather than luck.** The signature counter is always zero — a
credential that syncs to three devices cannot have a counter that both
increases on every use and agrees everywhere, and WebAuthn §6.1.1 permits zero
— so a passkey record only ever changes when the user creates or deletes one.
Last-write-wins settles it, the same rule accounts use. The merge loop is
written once, generically over rows, for the same reason: the idempotence bug
that took weeks to find was one subtle misreading of that rule in one place.

**Passkeys are deliberately not deduplicated**, unlike accounts. Two identical
records mean the user registered twice at one site; it stored both public keys
and may ask for either, so collapsing one would break a login that works.

**The CBOR is an encoder only, and that is the justification for hand-rolling
it.** The platform hands us a parsed request, so no CBOR from a relying party
is ever decoded here. A decoder would be attack surface; an encoder is a
function with no untrusted input, and the whole of it is forty lines.

## Features

- `qr-image` — decode a QR code out of a PNG or JPEG (desktop "add from image
  or screen grab"). Off by default so mobile builds do not carry an image
  decoder they have no use for.

## Tests

The test files are organised as the acceptance criteria, not as the modules:

```
tests/rfc6238.rs      RFC 6238 Appendix B, all three hashes  (spec §5)
tests/otpauth_uri.rs  parsing what issuers really emit
tests/migration.rs    Google Authenticator imports           (spec §5)
tests/vault.rs        editing, searching, sealing, refusals
tests/merge.rs        convergence                            (spec §3)
tests/backup.rs       export, import, wrong password         (spec §5)
tests/sync.rs         two and three devices converging        (spec §3)
tests/qr_image.rs     image decoding                         (spec §1)
tests/passkey.rs      WebAuthn, byte-for-byte vs tools/      (spec §6)
tests/properties.rs   laws: parsers never panic, merge converges
```

`tests/properties.rs` is the one to be careful with. The merge laws run at 512
cases in `make check`, which is not enough to trust a change to the merge rule
— the idempotence counterexample survived the whole project at 48. The comment
above `proptest_config` says how to crank it and what it costs.

```sh
make test     # from the repository root
```
