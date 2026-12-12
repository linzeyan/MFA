# Security

MFA holds the secrets that get people into their accounts. A bug here is worth
more to an attacker than a bug in most software this size, so please report
one rather than demonstrating it.

Nothing has been released yet, so there are no supported versions: the only
version is the tip of `main`.

## Reporting

**Use GitHub's private vulnerability reporting** — the "Report a
vulnerability" button under this repository's Security tab. That keeps the
report out of public view until there is something to upgrade to.

If that is unavailable, open an issue saying only that you have a security
report and asking for a contact address. Please do not put the details in a
public issue, a pull request or a commit message.

This is a one-person project, so expect acknowledgement in days rather than
hours. You will get a reply either way, including if the answer is "that is
intended, and here is why".

## What is in scope

- `crates/mfa-core` — TOTP, the `otpauth://` and migration parsers, the vault
  document and its merge rule, the file container, backup, the sync protocol,
  and the passkey keys, WebAuthn structures and ES256 signing.
- `crates/mfa-ffi` — the boundary the platform shells call across.
- `crates/mfa-sync-server` — the optional self-hosted server.
- The platform shells in `apple/`, `android/` and `windows/`, in particular
  their use of Keychain, Keystore, DPAPI, biometrics and the clipboard.

Especially welcome: anything that gets a secret out of the process, anything
that makes a parser panic or allocate without bound (they are fed by QR codes
from sites we do not control and by files from other people's disks), and
anything that makes two devices disagree about what the user deleted.

## What is already known, and decided

These are documented trade-offs, not findings. Say so if you think one is
wrong — that is a design argument, and worth having — but it is not a
vulnerability report.

- **The app lock is entirely the platform's.** There is no PIN of our own:
  Face ID, Touch ID, BiometricPrompt and Windows Hello each already fall back
  to a device credential that the OS rate-limits, and four to eight digits
  checked inside our own process would have been weaker than all of them. What
  keeps an attacker out is the vault's data key living in the platform's secure
  store, behind that gate. An app that cannot lock at all — no biometrics and
  no device passcode — says so rather than appearing to lock.
- **One password protects the backup file and every sync target's key file.**
  That is a deliberate choice (one password to remember), and the cost is that
  the password has more offline-attackable copies the more targets are
  enabled. Argon2id is therefore fixed at 64 MiB / 3 passes on every device,
  with no lighter preset for older phones.
- **A sync target is not trusted, a self-hosted server included.** It only
  ever holds ciphertext. The server is not a privileged position, which is why
  it has no account system.
- **A sync file we cannot decrypt is reported, never overwritten.** It may
  belong to someone else's sync set.
- **Secrets are in memory while the app is unlocked.** They are wiped on drop,
  redacted in debug output and compared in constant time, but an attacker who
  can read the process's memory has them.
- **The vault now holds complete login credentials, not only second factors.**
  Passkeys change what an unlocked vault is worth. A stolen TOTP seed still
  leaves an attacker needing the password; a stolen passkey does not — it *is*
  the login. Two consequences are open questions rather than settled
  trade-offs, and are tracked in the spec:
  - Whether the data key should be bound to user authentication
    (`SecAccessControl`, `setUserAuthenticationRequired`). It is not, and the
    reasons are real — binding it means a user who adds a fingerprint loses the
    vault, and every save would prompt — but that calculation was made when the
    vault held second factors only.
  - Whether revealing a secret key or exporting a backup should re-authenticate.
    They currently do not; being unlocked is enough.

  Signing with a passkey *does* prompt every time, on both platforms that
  implement it, so that path is covered. These are about the unlocked app
  itself.
- **The signature counter is always zero, deliberately.** A relying party
  cannot use it to detect a cloned authenticator, because a credential that
  syncs to three devices cannot have a counter that both increases on every use
  and agrees everywhere. The `BE` and `BS` flags tell the relying party exactly
  that, so it is informed rather than misled.
- **Passkey attestation is `none`.** We have nothing to attest with and do not
  pretend otherwise. A relying party that requires real attestation will refuse
  the credential, which is the correct outcome.

## What is not in scope

- Dependency advisories with no exploitable path here — please report those
  upstream. A dependency advisory that *is* exploitable through this code is
  very much in scope.
- The platform capabilities step 0 has not confirmed yet (`spike/README.md`).
  Those are open questions, tracked as such.
- Social engineering, physical access to an unlocked device, or a device whose
  OS is already compromised.
