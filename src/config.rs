//! The configuration section: `config/firebase.php`.

use std::collections::BTreeMap;

use laravel::config::{Env, Section};

/// The `firebase` settings, read from the environment like `config/firebase.php`.
///
/// Add projects, or change the default one, in your application's `with_config` callback, as you
/// would edit the published `config/firebase.php`:
///
/// ```ignore
/// use laravel_firebase::{Credentials, FirebaseConfig, ProjectConfig};
///
/// Application::configure()
///     .with_config(|config, _| {
///         let firebase = config.section_mut::<FirebaseConfig>();
///         firebase.projects.insert(
///             "other".into(),
///             ProjectConfig::new().credentials(Credentials::String("storage/other.json".into())),
///         );
///     })
/// ```
#[derive(Debug, Clone, Section)]
pub struct FirebaseConfig {
    /// The default project: `firebase.default`, from `FIREBASE_PROJECT` (`app`).
    #[env("FIREBASE_PROJECT", default = "app")]
    pub default: String,

    /// The projects, by name: `firebase.projects`. The `app` project reads the environment.
    #[env(with = projects_from_env)]
    pub projects: BTreeMap<String, ProjectConfig>,
}

/// The service account of a project: `firebase.projects.*.credentials`.
#[derive(Debug, Clone, PartialEq)]
pub enum Credentials {
    /// The JSON itself when it starts with `{`, else the path of the JSON file. A relative path
    /// resolves against the application's base path, like PHP's `base_path()`.
    String(String),
    /// The service account's JSON object, like PHP's array.
    Json(serde_json::Value),
}

/// One project's settings: an entry of `firebase.projects`.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct ProjectConfig {
    /// The service account: `credentials`, from `FIREBASE_CREDENTIALS` or else
    /// `GOOGLE_APPLICATION_CREDENTIALS`.
    pub credentials: Option<Credentials>,
    /// The Auth component: `auth`.
    pub auth: AuthConfig,
    /// The cache store for access tokens and Google's public keys: `cache_store`, from
    /// `FIREBASE_CACHE_STORE`. `None` uses the application's default store.
    pub cache_store: Option<String>,
    /// The HTTP client's options: `http_client_options`.
    pub http_client_options: HttpClientOptions,
}

impl ProjectConfig {
    /// A project without settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the service account.
    #[must_use]
    pub fn credentials(mut self, credentials: Credentials) -> Self {
        self.credentials = Some(credentials);
        self
    }

    /// Sets the Auth tenant: `auth.tenant_id`.
    #[must_use]
    pub fn tenant_id(mut self, tenant_id: impl Into<String>) -> Self {
        self.auth.tenant_id = Some(tenant_id.into());
        self
    }

    /// Sets the cache store: `cache_store`.
    #[must_use]
    pub fn cache_store(mut self, store: impl Into<String>) -> Self {
        self.cache_store = Some(store.into());
        self
    }
}

/// The `auth` settings of a project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AuthConfig {
    /// The tenant the Auth component works in: `auth.tenant_id`, from `FIREBASE_AUTH_TENANT_ID`.
    pub tenant_id: Option<String>,
}

/// The `http_client_options` settings of a project.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct HttpClientOptions {
    /// The proxy every API request goes through: `proxy`, from `FIREBASE_HTTP_CLIENT_PROXY`.
    pub proxy: Option<String>,
    /// The seconds a request may take: `timeout`, from `FIREBASE_HTTP_CLIENT_TIMEOUT`.
    pub timeout: Option<f64>,
}

/// An environment variable as PHP's `env()` reads it: unset, empty and `null` give `None`.
fn env_string(env: &Env, key: &str) -> Option<String> {
    env.get::<String>(key)
        .filter(|value| !value.is_empty() && !matches!(value.to_ascii_lowercase().as_str(), "null" | "(null)"))
}

fn projects_from_env(env: &Env) -> Option<BTreeMap<String, ProjectConfig>> {
    let project = ProjectConfig {
        credentials: env_string(env, "FIREBASE_CREDENTIALS")
            .or_else(|| env_string(env, "GOOGLE_APPLICATION_CREDENTIALS"))
            .map(Credentials::String),
        auth: AuthConfig {
            tenant_id: env_string(env, "FIREBASE_AUTH_TENANT_ID"),
        },
        cache_store: env_string(env, "FIREBASE_CACHE_STORE"),
        http_client_options: HttpClientOptions {
            proxy: env_string(env, "FIREBASE_HTTP_CLIENT_PROXY"),
            timeout: env_string(env, "FIREBASE_HTTP_CLIENT_TIMEOUT").and_then(|value| value.parse().ok()),
        },
    };
    Some(BTreeMap::from([("app".to_owned(), project)]))
}
