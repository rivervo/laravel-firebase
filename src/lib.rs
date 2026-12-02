//! The Firebase Admin SDK for Laravel Rust: a port of
//! [kreait/laravel-firebase](https://github.com/kreait/laravel-firebase) and the parts of
//! [kreait/firebase-php](https://github.com/beste/firebase-php) it exposes.
//!
//! 0.1 covers the project manager, service account credentials, Cloud Messaging and Auth. See the
//! [README](https://github.com/rivervo/laravel-firebase) for the guide.

mod auth;
mod config;
mod credentials;
mod error;
mod manager;
mod messaging;
mod provider;

pub use crate::auth::{Auth, UserMetadata, UserProperties, UserRecord, VerifiedIdToken};
pub use crate::config::{AuthConfig, Credentials, FirebaseConfig, HttpClientOptions, ProjectConfig};
pub use crate::credentials::ServiceAccount;
pub use crate::error::FirebaseError;
pub use crate::manager::{FirebaseProject, FirebaseProjectManager};
pub use crate::messaging::{
    CloudMessage, MessageTarget, Messaging, MulticastSendReport, Notification, RegistrationTokenValidation, SendReport,
    TopicManagementResult,
};
pub use crate::provider::FirebaseServiceProvider;

/// The application's project manager: the `Firebase` facade.
///
/// ```ignore
/// let messaging = laravel_firebase::firebase().await?.messaging()?;
/// let auth = laravel_firebase::firebase().await?.project(Some("other"))?.auth()?;
/// ```
///
/// # Errors
///
/// Fails when the [`FirebaseServiceProvider`] isn't registered.
pub async fn firebase() -> laravel::Result<laravel::container::Inject<FirebaseProjectManager>> {
    laravel::container::resolve::<FirebaseProjectManager>().await
}
