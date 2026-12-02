//! The errors: firebase-php's exceptions.

/// What can go wrong talking to Firebase. Each variant is the firebase-php exception of the same
/// name; find it on a `laravel::Error` with `error.downcast_ref::<FirebaseError>()`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FirebaseError {
    /// A project isn't configured, credentials can't be read, or an argument is invalid:
    /// `InvalidArgumentException`.
    #[error("{0}")]
    InvalidArgument(String),

    /// Messaging: the message is invalid (HTTP 400): `Messaging\InvalidMessage`.
    #[error("{0}")]
    InvalidMessage(String),
    /// Messaging: the credentials were refused (HTTP 401 or 403): `Messaging\AuthenticationError`.
    #[error("{0}")]
    AuthenticationError(String),
    /// Messaging: the target, such as a registration token, isn't known (HTTP 404):
    /// `Messaging\NotFound`.
    #[error("{0}")]
    NotFound(String),
    /// Messaging: too many messages (HTTP 429): `Messaging\QuotaExceeded`.
    #[error("{0}")]
    QuotaExceeded(String),
    /// Messaging: Firebase failed (HTTP 500): `Messaging\ServerError`.
    #[error("{0}")]
    ServerError(String),
    /// Messaging: Firebase is unavailable (HTTP 503): `Messaging\ServerUnavailable`.
    #[error("{0}")]
    ServerUnavailable(String),
    /// Messaging: any other failure: `MessagingException`.
    #[error("{0}")]
    MessagingError(String),

    /// Auth: no user has the uid, email or phone number: `Auth\UserNotFound`.
    #[error("{0}")]
    UserNotFound(String),
    /// Auth: another user has the email: `Auth\EmailExists`.
    #[error("{0}")]
    EmailExists(String),
    /// Auth: another user has the phone number: `Auth\PhoneNumberExists`.
    #[error("{0}")]
    PhoneNumberExists(String),
    /// Auth: the ID token can't be verified: `Auth\FailedToVerifyToken`.
    #[error("{0}")]
    FailedToVerifyToken(String),
    /// Auth: the ID token was issued before the user's tokens were revoked: `Auth\RevokedIdToken`.
    #[error("The Firebase ID token has been revoked.")]
    RevokedIdToken,
    /// Auth: the ID token's user is disabled: `Auth\UserDisabled`.
    #[error("The user is disabled.")]
    UserDisabled,
    /// Auth: any other failure: `AuthException`.
    #[error("{0}")]
    AuthError(String),
}
