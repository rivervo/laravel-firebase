//! The service provider: `ServiceProvider`.

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::auth::Auth;
use crate::config::FirebaseConfig;
use crate::manager::FirebaseProjectManager;
use crate::messaging::Messaging;

/// Registers the [`FirebaseConfig`] section, read from the environment like
/// `config/firebase.php`, the [`FirebaseProjectManager`], and the default project's [`Auth`] and
/// [`Messaging`] components:
///
/// ```ignore
/// use laravel_firebase::FirebaseServiceProvider;
///
/// Application::configure()
///     .with_providers(|providers| {
///         providers.add(FirebaseServiceProvider);
///     })
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct FirebaseServiceProvider;

impl ServiceProvider for FirebaseServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(async |app| {
            let config = app.config().section::<FirebaseConfig>().clone();
            let base_path = app.config().section::<laravel::config::app::App>().base_path.clone();
            Ok(FirebaseProjectManager::new(config, base_path))
        });
        app.singleton(async |app| {
            let manager = app.resolve::<FirebaseProjectManager>().await?;
            Ok::<Auth, laravel::Error>(manager.auth()?)
        });
        app.singleton(async |app| {
            let manager = app.resolve::<FirebaseProjectManager>().await?;
            Ok::<Messaging, laravel::Error>(manager.messaging()?)
        });
    }
}
