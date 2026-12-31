//! Passkeys: WebAuthn credentials the vault stores, syncs and signs with.
//!
//! A passkey is not a second factor that the user can read off the screen and
//! type. It is a P-256 private key, and it is only ever useful when the
//! operating system comes and asks us to sign with it — through an AutoFill
//! credential provider on Apple platforms, a `CredentialProviderService` on
//! Android. So this module is the half of the feature that can be written
//! once and tested on any machine, and the shells are the half that cannot.
//!
//! What the core does: hold the key, build the authenticator data, and sign.
//! What the platform does: everything about *who is asking* — the origin
//! check, the client data, the user's consent. The shell hands us a
//! `clientDataHash` and we sign over it. We never see the client data itself,
//! never parse anything a relying party sent, and never decide whether a
//! request is legitimate. On Apple platforms the OS has decided that before it
//! asks; on Android it has not, and the shell must refuse a caller that is not
//! a browser it knows.
//!
//! Two decisions worth knowing before changing anything here:
//!
//! **The signature counter is always zero.** WebAuthn allows it (§6.1.1: a
//! counter of 0 means the authenticator does not support one) and every
//! synced-passkey implementation does the same, because a counter cannot both
//! increase on every use and be the same on three devices. Were it to
//! increment, two devices signing while offline would diverge, and a counter
//! that goes backwards is exactly what a relying party treats as a cloned
//! authenticator. Zero is not a compromise here; it is the only coherent
//! answer for a credential that syncs, and it is why passkeys need nothing
//! added to the merge rule.
//!
//! **Backup eligible and backed up are both set** (`BE` and `BS` in the
//! flags). They are not decoration: they tell the relying party that this
//! credential exists on more than one device, which is what lets a site stop
//! insisting the user enrol a second one. Clearing them would be a lie in the
//! other direction — these keys really are synced and really are in a backup.

use core::fmt;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::cbor;
use crate::crypto::{self, random_bytes, DataKey};
use crate::error::{Error, Result};
use crate::vault::Millis;

/// Identifies this authenticator to relying parties.
///
/// Fixed, and the same on every device, because the credential is the same
/// credential wherever it is used. A site may key a policy off it, so it must
/// never change once anything has been registered with it. It is ours alone
/// and is not registered in any public AAGUID list yet.
pub const AAGUID: [u8; 16] = [
    0xee, 0x65, 0xc4, 0x24, 0x94, 0x01, 0x4e, 0xbb, 0xb7, 0xae, 0x0c, 0xa2, 0x81, 0x57, 0x83, 0x97,
];

/// Length of the credential id we mint. Opaque to the relying party, which
/// stores it and hands it back; 32 bytes is comfortably beyond guessing and
/// well inside what every implementation accepts.
const CREDENTIAL_ID_LEN: usize = 32;

/// `Vec<u8>` as Base64 in the vault's JSON.
///
/// These two fields are handles, not secrets — the relying party chose one and
/// stores the other — but they are still bytes, and bytes as a JSON array of
/// numbers is four times the size for no benefit.
mod b64 {
    use base64::Engine as _;
    use serde::{Deserialize, Deserializer, Serializer};

    use super::BASE64;

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&BASE64.encode(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        BASE64
            .decode(text.as_bytes())
            .map_err(serde::de::Error::custom)
    }
}

/// `UP`: the user was present.
const FLAG_USER_PRESENT: u8 = 0x01;
/// `UV`: the user was verified (biometrics or device credential).
const FLAG_USER_VERIFIED: u8 = 0x04;
/// `BE`: this credential may be backed up.
const FLAG_BACKUP_ELIGIBLE: u8 = 0x08;
/// `BS`: this credential is backed up.
const FLAG_BACKED_UP: u8 = 0x10;
/// `AT`: attested credential data follows, which only a registration carries.
const FLAG_ATTESTED: u8 = 0x40;

/// A passkey's P-256 private key.
///
/// Wipes on drop, redacts itself in `Debug`, compares in constant time, and
/// serialises as Base64 — the same contract as [`crate::secret::Secret`], for
/// the same reasons.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct PasskeyKey([u8; 32]);

impl PasskeyKey {
    /// A new random key.
    pub fn generate() -> Self {
        // Rejection sampling: a scalar has to be in [1, n). Out-of-range is
        // astronomically unlikely, but "astronomically unlikely" is not the
        // same as "cannot happen", and the alternative is an invalid key.
        loop {
            let mut bytes = [0u8; 32];
            random_bytes(&mut bytes);
            if SigningKey::from_slice(&bytes).is_ok() {
                return Self(bytes);
            }
            bytes.zeroize();
        }
    }

    /// Wraps raw scalar bytes, rejecting anything that is not a valid key.
    pub fn from_bytes(bytes: [u8; 32]) -> Result<Self> {
        SigningKey::from_slice(&bytes).map_err(|_| Error::InvalidKey)?;
        Ok(Self(bytes))
    }

    fn signing_key(&self) -> Result<SigningKey> {
        SigningKey::from_slice(&self.0).map_err(|_| Error::InvalidKey)
    }

    /// The raw scalar. Named to make every use site obvious in review.
    pub fn expose(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for PasskeyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PasskeyKey(<redacted, 32 bytes>)")
    }
}

/// The key that seals every passkey's private key inside the vault document.
///
/// A third key, separate from the vault's data key and from the sync key, and
/// the separation is the whole point. Deciding *which* passkeys to offer a
/// site needs the record but not the signature — and on Android that decision
/// is made inside `onBeginGetCredentialRequest`, a system callback with no
/// Activity and no window, so nothing there can ask the user to authenticate.
/// With the private keys behind a key of their own, listing needs only the
/// data key and signing needs this one, which is what makes it possible to
/// bind *this* key to user authentication without silently switching the
/// feature off (spec §4, question 12).
///
/// Shared by every device in a sync set, because a passkey created on one has
/// to sign on another. It travels in `mfa-sync.key` beside the sync key; see
/// [`crate::sync::wrap_keys`].
pub type CredentialKey = DataKey;

/// A passkey's private key, sealed with the [`CredentialKey`].
///
/// An inner layer inside the vault document rather than a file of its own.
/// That choice is what keeps the merge rule untouched: `Vault::merge` never
/// looks at a private key, so these bytes are opaque field content that rides
/// along with the record, and commutativity and idempotence hold with nothing
/// added to them. It also means the ciphertext passes through a sync file and
/// a backup unchanged — both of those re-encrypt the *document*, and the inner
/// layer is simply part of it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedKey {
    #[serde(with = "b64")]
    nonce: Vec<u8>,
    #[serde(with = "b64")]
    ciphertext: Vec<u8>,
}

/// Redacted, like [`PasskeyKey`], and the existing test for that caught this
/// when `Debug` was derived here.
///
/// A ciphertext is useless without the credential key, so printing it is not a
/// leak today. It would become one retroactively the day that key leaks, and
/// logs outlive the decision that put them there — which is the whole argument
/// for the project's rule that `Debug` carries no secret material at all,
/// rather than only the material that is secret right now.
impl fmt::Debug for SealedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "SealedKey(<redacted, {} bytes sealed>)",
            self.ciphertext.len()
        )
    }
}

impl SealedKey {
    /// What is authenticated alongside the key: the record it belongs to.
    ///
    /// Without this, two sealed keys can be swapped between records and both
    /// still decrypt — the result being that a site's challenge gets signed
    /// with another site's key, which is a credential-substitution bug rather
    /// than a decryption failure, so nothing would notice.
    ///
    /// Length-prefixed rather than concatenated. `credential_id` is a fixed 32
    /// bytes when *we* mint it, but a record read off someone else's disk can
    /// carry any length, and `id || rp_id` is ambiguous the moment the length
    /// can vary: an attacker who controls both fields can produce two
    /// different records with the same associated data.
    fn aad(credential_id: &[u8], rp_id: &str) -> Vec<u8> {
        let mut aad = Vec::with_capacity(8 + credential_id.len() + rp_id.len());
        aad.extend_from_slice(&(credential_id.len() as u64).to_be_bytes());
        aad.extend_from_slice(credential_id);
        aad.extend_from_slice(rp_id.as_bytes());
        aad
    }

    /// Seals a private key for one specific record.
    ///
    /// Public because a known-answer test needs a known key and
    /// [`Passkey::create`] mints a random one, and because the record-binding
    /// above is only testable if the pairing can be got wrong on purpose.
    /// Nothing in the app calls this: `create` does the sealing, which is what
    /// keeps the `credential_id`/`rp_id` arguments honest in normal use.
    pub fn seal(
        key: &PasskeyKey,
        credential: &CredentialKey,
        credential_id: &[u8],
        rp_id: &str,
    ) -> Result<Self> {
        let nonce = crypto::random_nonce();
        let ciphertext = crypto::encrypt(
            credential,
            &nonce,
            &Self::aad(credential_id, rp_id),
            key.expose(),
        )?;
        Ok(Self {
            nonce: nonce.to_vec(),
            ciphertext,
        })
    }

    /// Opens a sealed key, requiring the record it was sealed for.
    pub fn open(
        &self,
        credential: &CredentialKey,
        credential_id: &[u8],
        rp_id: &str,
    ) -> Result<PasskeyKey> {
        let nonce: [u8; crypto::NONCE_LEN] = self
            .nonce
            .as_slice()
            .try_into()
            .map_err(|_| Error::WrongCredentialKey)?;

        let mut plaintext = crypto::decrypt(
            credential,
            &nonce,
            &Self::aad(credential_id, rp_id),
            &self.ciphertext,
        )
        .ok_or(Error::WrongCredentialKey)?;

        let array: [u8; 32] = plaintext
            .as_slice()
            .try_into()
            .map_err(|_| Error::WrongCredentialKey)?;
        plaintext.zeroize();

        PasskeyKey::from_bytes(array)
    }
}

impl PartialEq for PasskeyKey {
    fn eq(&self, other: &Self) -> bool {
        self.0.ct_eq(&other.0).into()
    }
}

impl Eq for PasskeyKey {}

impl Serialize for PasskeyKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> core::result::Result<S::Ok, S::Error> {
        let mut encoded = BASE64.encode(self.0);
        let result = serializer.serialize_str(&encoded);
        encoded.zeroize();
        result
    }
}

impl<'de> Deserialize<'de> for PasskeyKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> core::result::Result<Self, D::Error> {
        let mut text = String::deserialize(deserializer)?;
        let decoded = BASE64.decode(text.as_bytes());
        text.zeroize();

        let mut bytes = decoded.map_err(|_| serde::de::Error::custom("not Base64"))?;
        let array: [u8; 32] = bytes
            .as_slice()
            .try_into()
            .map_err(|_| serde::de::Error::custom("wrong key length"))?;
        bytes.zeroize();

        Self::from_bytes(array).map_err(serde::de::Error::custom)
    }
}

/// One passkey, as it sits in the vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passkey {
    /// The relying party id: `github.com`. Whether a caller may ask for it is
    /// for the shell to know (see the module documentation).
    pub rp_id: String,
    /// What the site calls itself, for the list. Sites do not always send one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rp_name: Option<String>,
    /// The site's own opaque handle for this user account, Base64.
    #[serde(with = "b64")]
    pub user_handle: Vec<u8>,
    /// The account as the site named it, usually an email address.
    pub user_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_display_name: Option<String>,
    /// Our handle for the credential, Base64. The site stores this and hands
    /// it back when it wants a signature.
    #[serde(with = "b64")]
    pub credential_id: Vec<u8>,
    /// The private key, sealed with the [`CredentialKey`].
    ///
    /// Everything above this line is plaintext in the document, and that is
    /// deliberate: it is exactly what a credential provider needs to answer
    /// "do you have anything for this site, and what is it called", which is
    /// a question it has to answer with no way to authenticate the user.
    pub key: SealedKey,
    pub created_at: Millis,
}

/// What a registration hands back to the relying party.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    pub credential_id: Vec<u8>,
    /// CBOR, the `attestationObject` of a WebAuthn registration response.
    pub attestation_object: Vec<u8>,
    /// The same authenticator data that is inside the attestation object.
    /// Some platforms want it separately; building it twice would risk the
    /// two disagreeing.
    pub authenticator_data: Vec<u8>,
}

/// What signing in hands back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assertion {
    pub credential_id: Vec<u8>,
    pub authenticator_data: Vec<u8>,
    /// ASN.1 DER, which is what ES256 means in WebAuthn.
    pub signature: Vec<u8>,
    /// Echoed back so the site can tell which of its accounts signed.
    pub user_handle: Vec<u8>,
}

impl Passkey {
    /// Mints a passkey for a site.
    ///
    /// `user_handle` is the site's, not ours: it comes from the registration
    /// request and has to be echoed back on every assertion.
    pub fn create(
        rp_id: impl Into<String>,
        rp_name: Option<String>,
        user_handle: Vec<u8>,
        user_name: impl Into<String>,
        user_display_name: Option<String>,
        credential: &CredentialKey,
        now: Millis,
    ) -> Result<Self> {
        let rp_id = rp_id.into();
        if rp_id.is_empty() {
            return Err(Error::InvalidParameter("empty".to_owned(), "rp_id"));
        }
        // The handle is what distinguishes two accounts on the same site; a
        // site that sends none has given us no way to tell them apart, and
        // WebAuthn requires it.
        if user_handle.is_empty() {
            return Err(Error::InvalidParameter("empty".to_owned(), "user_handle"));
        }
        // 64 bytes is the limit WebAuthn sets, and a longer one means we have
        // misread the request rather than that a site needs more room.
        if user_handle.len() > 64 {
            return Err(Error::InvalidParameter(
                "longer than 64 bytes".to_owned(),
                "user_handle",
            ));
        }

        let mut credential_id = vec![0u8; CREDENTIAL_ID_LEN];
        random_bytes(&mut credential_id);

        // Sealed here rather than by the caller: the credential id and the
        // relying party are authenticated with the key, so the only place that
        // can get the pairing right is the place that mints both.
        let key = SealedKey::seal(&PasskeyKey::generate(), credential, &credential_id, &rp_id)?;

        Ok(Self {
            rp_id,
            rp_name,
            user_handle,
            user_name: user_name.into(),
            user_display_name,
            credential_id,
            key,
            created_at: now,
        })
    }

    /// Opens the private key, for the three operations that need it.
    fn private_key(&self, credential: &CredentialKey) -> Result<PasskeyKey> {
        self.key.open(credential, &self.credential_id, &self.rp_id)
    }

    /// SHA-256 of the relying party id, which is what goes into the
    /// authenticator data rather than the id itself.
    fn rp_id_hash(&self) -> [u8; 32] {
        Sha256::digest(self.rp_id.as_bytes()).into()
    }

    /// The public key as a COSE_Key, CTAP2 canonical CBOR.
    ///
    /// Map keys in canonical order: 1 (kty), 3 (alg), -1 (crv), -2 (x),
    /// -3 (y). Positive integers sort before negative ones in canonical CBOR,
    /// so writing them in this order is the sort — see [`crate::cbor`].
    pub fn public_key_cose(&self, credential: &CredentialKey) -> Result<Vec<u8>> {
        let verifying = *self.private_key(credential)?.signing_key()?.verifying_key();
        let point = verifying.as_affine().to_encoded_point(false);
        let x = point.x().ok_or(Error::InvalidKey)?;
        let y = point.y().ok_or(Error::InvalidKey)?;

        let mut map = cbor::Map::new();
        // kty: 2 (EC2)
        map.push(cbor::uint(1), cbor::uint(2));
        // alg: -7 (ES256)
        map.push(cbor::uint(3), cbor::nint(6));
        // crv: 1 (P-256)
        map.push(cbor::nint(0), cbor::uint(1));
        map.push(cbor::nint(1), cbor::bytes(x));
        map.push(cbor::nint(2), cbor::bytes(y));
        Ok(map.finish())
    }

    /// Authenticator data: `rpIdHash || flags || signCount [|| attested]`.
    ///
    /// The attested block is present exactly when `public_key_cose` is, which
    /// is what keeps the `AT` flag and the block itself from disagreeing. It
    /// arrives already computed rather than being derived here, so a
    /// registration opens the sealed private key once instead of twice.
    fn authenticator_data(
        &self,
        user_verified: bool,
        public_key_cose: Option<&[u8]>,
    ) -> Result<Vec<u8>> {
        let mut flags = FLAG_USER_PRESENT | FLAG_BACKUP_ELIGIBLE | FLAG_BACKED_UP;
        if user_verified {
            flags |= FLAG_USER_VERIFIED;
        }
        if public_key_cose.is_some() {
            flags |= FLAG_ATTESTED;
        }

        let mut out = Vec::with_capacity(37);
        out.extend_from_slice(&self.rp_id_hash());
        out.push(flags);
        // signCount, big-endian. Always zero; see the module docs.
        out.extend_from_slice(&0u32.to_be_bytes());

        if let Some(cose) = public_key_cose {
            out.extend_from_slice(&AAGUID);
            let length = u16::try_from(self.credential_id.len())
                .map_err(|_| Error::InvalidParameter("too long".to_owned(), "credential_id"))?;
            out.extend_from_slice(&length.to_be_bytes());
            out.extend_from_slice(&self.credential_id);
            out.extend_from_slice(cose);
        }

        Ok(out)
    }

    /// The registration response for a freshly created passkey.
    ///
    /// Attestation format `none`: we have nothing to attest with and would
    /// gain nothing by pretending. A relying party that demands real
    /// attestation will refuse the credential, which is the correct outcome
    /// rather than something to work around.
    pub fn registration(
        &self,
        credential: &CredentialKey,
        user_verified: bool,
    ) -> Result<Registration> {
        let cose = self.public_key_cose(credential)?;
        let authenticator_data = self.authenticator_data(user_verified, Some(&cose))?;

        // Canonical order for text keys is by length, then bytes: "fmt" (3),
        // "attStmt" (7), "authData" (8).
        let mut map = cbor::Map::new();
        map.push(cbor::text("fmt"), cbor::text("none"));
        map.push(cbor::text("attStmt"), cbor::empty_map());
        map.push(cbor::text("authData"), cbor::bytes(&authenticator_data));

        Ok(Registration {
            credential_id: self.credential_id.clone(),
            attestation_object: map.finish(),
            authenticator_data,
        })
    }

    /// Signs in.
    ///
    /// `client_data_hash` comes from whoever built the client data; the shell
    /// has made sure who that is. The signature covers the authenticator data
    /// followed by that hash, in that order — getting the order wrong produces
    /// a signature that verifies against nothing and is the classic way to
    /// fail this silently.
    pub fn assertion(
        &self,
        credential: &CredentialKey,
        client_data_hash: &[u8; 32],
        user_verified: bool,
    ) -> Result<Assertion> {
        let authenticator_data = self.authenticator_data(user_verified, None)?;

        let mut signed = Vec::with_capacity(authenticator_data.len() + 32);
        signed.extend_from_slice(&authenticator_data);
        signed.extend_from_slice(client_data_hash);

        let key = self.private_key(credential)?.signing_key()?;
        let signature: Signature = key.sign(&signed);

        Ok(Assertion {
            credential_id: self.credential_id.clone(),
            authenticator_data,
            signature: signature.to_der().as_bytes().to_vec(),
            user_handle: self.user_handle.clone(),
        })
    }

    /// Re-seals the private key under a different [`CredentialKey`].
    ///
    /// Needed when a device that already has passkeys joins a sync set: the
    /// set has a credential key of its own, and records sealed with this
    /// device's old one would be unreadable everywhere, including here. Called
    /// by [`crate::vault::Vault::adopt_credential_key`], which does the whole
    /// vault or none of it.
    pub(crate) fn reseal(&mut self, from: &CredentialKey, to: &CredentialKey) -> Result<()> {
        let key = self.private_key(from)?;
        self.key = SealedKey::seal(&key, to, &self.credential_id, &self.rp_id)?;
        Ok(())
    }

    /// What to show in a list: the site, and the account within it.
    pub fn display_name(&self) -> String {
        if self.user_name.is_empty() {
            self.rp_id.clone()
        } else {
            format!("{} ({})", self.rp_id, self.user_name)
        }
    }
}
