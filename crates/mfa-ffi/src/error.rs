//! The error type the bindings see.
//!
//! Every platform needs two things from a failure: something to show the user,
//! and enough structure to decide what to do next — a wrong backup password
//! means ask again, a corrupt file means do not. So the error carries a
//! message and a kind, and nothing else; the core's variants are a detail the
//! UI should not have to match on exhaustively.

use mfa_core::Error as CoreError;

/// What kind of failure it was, for the UI to branch on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, uniffi::Enum)]
pub enum ErrorKind {
    /// The QR code or pasted text was not something we can add.
    BadUri,
    /// The secret or the TOTP parameters are unusable.
    BadAccount,
    /// The backup password was wrong. Ask again.
    WrongPassword,
    /// The file is for us but will not decrypt with the key we have.
    CannotDecrypt,
    /// The file is truncated, altered, or not one of ours.
    BadFile,
    /// Written by a newer version of the app.
    TooNew,
    /// A Google Authenticator export that is not fully scanned yet.
    IncompleteImport,
    /// No account with that id.
    NotFound,
    /// Something we deliberately do not support, such as HOTP.
    Unsupported,
    /// The image held no QR code.
    NoQrCode,
    /// A group name that is empty or already taken.
    BadGroupName,
    /// Anything else.
    Other,
}

/// A failure, as the bindings see it.
///
/// The sentence field is `detail` and not `message` because this is an error
/// type, and UniFFI turns an error variant into a Kotlin subclass of
/// `Throwable` — which already has a `message`. A field by that name generates
/// a class that does not compile: "'message' hides member of supertype
/// 'Throwable' and needs an 'override' modifier", and the generated file is
/// not ours to patch. Swift binds the associated values positionally, so it
/// does not care what this is called.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum MfaError {
    #[error("{detail}")]
    Failed { kind: ErrorKind, detail: String },
}

impl MfaError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            MfaError::Failed { kind, .. } => *kind,
        }
    }

    pub(crate) fn of(kind: ErrorKind, detail: impl Into<String>) -> Self {
        MfaError::Failed {
            kind,
            detail: detail.into(),
        }
    }

    pub(crate) fn not_found(id: &str) -> Self {
        Self::of(ErrorKind::NotFound, format!("no account with id {id}"))
    }

    /// For a request whose shape is wrong before anything is looked up — a
    /// client data hash that is not 32 bytes, say. The platform built it, so
    /// this is a bug in the shell rather than something to show a user, and
    /// the message is written for whoever is reading the crash report.
    pub(crate) fn bad_request(detail: impl Into<String>) -> Self {
        Self::of(ErrorKind::BadAccount, detail)
    }
}

impl From<CoreError> for MfaError {
    fn from(error: CoreError) -> Self {
        // The message is always the core's own: it is written to be shown.
        let kind = match &error {
            CoreError::NotOtpauthUri
            | CoreError::NotMigrationUri
            | CoreError::MissingSecret
            | CoreError::MissingLabel
            | CoreError::InvalidParameter(..)
            | CoreError::InvalidPercentEncoding
            | CoreError::MalformedMigrationData
            | CoreError::MalformedProtobuf
            | CoreError::MismatchedBatch => ErrorKind::BadUri,

            CoreError::InvalidSecret
            | CoreError::EmptySecret
            | CoreError::UnsupportedAlgorithm(_)
            | CoreError::UnsupportedDigits(_)
            | CoreError::UnsupportedPeriod(_) => ErrorKind::BadAccount,

            CoreError::WrongPassword => ErrorKind::WrongPassword,
            CoreError::DecryptionFailed => ErrorKind::CannotDecrypt,
            // Not `NotFound`, which is what a shell would reach for. The
            // record exists and is listed; what failed is the inner seal on
            // its private key. A provider told "no such passkey" offers to
            // register a new credential, which replaces one the user still
            // has on their other devices.
            CoreError::WrongCredentialKey => ErrorKind::CannotDecrypt,

            CoreError::WrongFileKind { .. }
            | CoreError::CorruptFile
            | CoreError::MalformedVault
            | CoreError::UnsupportedCipher(_)
            | CoreError::UnsupportedKdf(_)
            | CoreError::KeyDerivationFailed => ErrorKind::BadFile,

            CoreError::NoSuchAccount | CoreError::NoSuchPasskey | CoreError::NoSuchGroup => {
                ErrorKind::NotFound
            }
            CoreError::EmptyGroupName | CoreError::DuplicateGroupName => ErrorKind::BadGroupName,
            // A key that is not a usable scalar can only have come out of a
            // vault file, so it says the same thing as any other corruption.
            CoreError::InvalidKey => ErrorKind::BadFile,
            CoreError::UnsupportedFormat { .. } => ErrorKind::TooNew,
            CoreError::IncompleteBatch { .. } => ErrorKind::IncompleteImport,
            CoreError::UnsupportedOtpType(_) => ErrorKind::Unsupported,

            CoreError::UnreadableImage | CoreError::NoQrCodeFound => ErrorKind::NoQrCode,

            _ => ErrorKind::Other,
        };
        MfaError::of(kind, error.to_string())
    }
}

pub type Result<T> = core::result::Result<T, MfaError>;
