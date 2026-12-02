//! Service account credentials, the OAuth 2.0 access tokens they get from Google, and the HTTP
//! client every component sends its requests through.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jsonwebtoken::{Algorithm, EncodingKey, Header};
use laravel::cache::Repository;
use laravel::http::client::{self, PendingRequest, reqwest};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::{Credentials, ProjectConfig};
use crate::error::FirebaseError;

/// The scopes firebase-php asks access tokens for.
const SCOPES: &str = "https://www.googleapis.com/auth/cloud-platform \
https://www.googleapis.com/auth/firebase \
https://www.googleapis.com/auth/firebase.database \
https://www.googleapis.com/auth/firebase.messaging \
https://www.googleapis.com/auth/firebase.remoteconfig \
https://www.googleapis.com/auth/userinfo.email \
https://www.googleapis.com/auth/securetoken";

const DEFAULT_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";

/// A service account, read from the JSON file the Firebase console generates.
#[derive(Clone, Deserialize, Serialize)]
#[non_exhaustive]
pub struct ServiceAccount {
    /// `project_id`.
    pub project_id: String,
    /// `client_email`.
    pub client_email: String,
    /// `private_key`, PEM encoded.
    pub private_key: String,
    /// `private_key_id`.
    #[serde(default)]
    pub private_key_id: Option<String>,
    /// `client_id`.
    #[serde(default)]
    pub client_id: Option<String>,
    /// `token_uri`.
    #[serde(default)]
    pub token_uri: Option<String>,
}

impl std::fmt::Debug for ServiceAccount {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ServiceAccount")
            .field("project_id", &self.project_id)
            .field("client_email", &self.client_email)
            .field("private_key", &"[redacted]")
            .finish_non_exhaustive()
    }
}

impl ServiceAccount {
    /// Reads a service account from its JSON.
    ///
    /// # Errors
    ///
    /// Fails when the JSON isn't a service account with a project ID, client email and private
    /// key.
    pub fn from_json(json: &Value) -> Result<Self, FirebaseError> {
        for field in ["project_id", "client_email", "private_key"] {
            if json.get(field).and_then(Value::as_str).is_none_or(str::is_empty) {
                return Err(FirebaseError::InvalidArgument(format!(
                    "Invalid service account: the field \"{field}\" is missing"
                )));
            }
        }
        serde_json::from_value(json.clone())
            .map_err(|error| FirebaseError::InvalidArgument(format!("Invalid service account: {error}")))
    }

    /// Reads the configured credentials: PHP's `resolveJsonCredentials` and `withServiceAccount`.
    pub(crate) fn from_credentials(credentials: &Credentials, base_path: &Path) -> Result<Self, FirebaseError> {
        let json = match credentials {
            Credentials::Json(json) => json.clone(),
            Credentials::String(value) if value.starts_with('{') => parse(value)?,
            Credentials::String(path) => {
                let absolute = path.starts_with('/') || path.contains(":\\");
                let path = if absolute {
                    Path::new(path).to_path_buf()
                } else {
                    base_path.join(path)
                };
                let contents = std::fs::read_to_string(&path).map_err(|error| {
                    FirebaseError::InvalidArgument(format!(
                        "Invalid service account: {} can not be read: {error}",
                        path.display()
                    ))
                })?;
                parse(&contents)?
            }
        };
        Self::from_json(&json)
    }

    /// Signs claims with the private key: RS256, with the key ID in the header.
    pub(crate) fn sign(&self, claims: &Value) -> Result<String, FirebaseError> {
        let key = EncodingKey::from_rsa_pem(self.private_key.as_bytes())
            .map_err(|error| FirebaseError::InvalidArgument(format!("Invalid service account private key: {error}")))?;
        let mut header = Header::new(Algorithm::RS256);
        header.kid.clone_from(&self.private_key_id);
        jsonwebtoken::encode(&header, claims, &key)
            .map_err(|error| FirebaseError::InvalidArgument(format!("Unable to sign the token: {error}")))
    }
}

fn parse(json: &str) -> Result<Value, FirebaseError> {
    serde_json::from_str(json)
        .map_err(|error| FirebaseError::InvalidArgument(format!("Invalid service account: {error}")))
}

/// Seconds since the Unix epoch.
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

/// Sends a project's API requests, authenticated with its service account's access token.
#[derive(Debug)]
pub(crate) struct GoogleClient {
    pub(crate) service_account: ServiceAccount,
    pub(crate) config: ProjectConfig,
}

#[derive(Deserialize, Serialize)]
struct AccessToken {
    access_token: String,
    expires_in: u64,
}

impl GoogleClient {
    pub(crate) fn new(service_account: ServiceAccount, config: ProjectConfig) -> Arc<Self> {
        Arc::new(Self {
            service_account,
            config,
        })
    }

    /// The configured cache store: `cache_store`, else the default store.
    pub(crate) fn cache(&self) -> laravel::Result<Repository> {
        match &self.config.cache_store {
            Some(store) => laravel::cache::store(store),
            None => laravel::cache::manager().default_store(),
        }
    }

    /// Applies the HTTP client options to a request.
    pub(crate) fn options(&self, mut request: PendingRequest) -> laravel::Result<PendingRequest> {
        let options = &self.config.http_client_options;
        if let Some(timeout) = options.timeout {
            request = request.timeout(Duration::from_secs_f64(timeout));
        }
        if let Some(proxy) = &options.proxy {
            let proxy = reqwest::Proxy::all(proxy)
                .map_err(|error| FirebaseError::InvalidArgument(format!("Invalid HTTP proxy: {error}")))?;
            request = request.configure_transport(move |transport| transport.proxy(proxy.clone()));
        }
        Ok(request)
    }

    /// An OAuth 2.0 access token for the service account, cached until a minute before it
    /// expires.
    pub(crate) async fn access_token(&self) -> laravel::Result<String> {
        let key = format!("laravel-firebase.access_token.{}", self.service_account.client_email);
        let cache = self.cache()?;
        if let Some(token) = cache.get::<String>(&key).await? {
            return Ok(token);
        }

        let now = now();
        let token_uri = self.service_account.token_uri.as_deref().unwrap_or(DEFAULT_TOKEN_URI);
        let assertion = self.service_account.sign(&json!({
            "iss": self.service_account.client_email,
            "scope": SCOPES,
            "aud": token_uri,
            "iat": now,
            "exp": now + 3600,
        }))?;
        let response = self
            .options(client::post(token_uri))?
            .form([
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", assertion.as_str()),
            ])
            .await?;
        if !response.successful() {
            return Err(FirebaseError::InvalidArgument(format!(
                "Unable to fetch an access token for the service account: {}",
                response.text()
            ))
            .into());
        }
        let token: AccessToken = response.json()?;
        let ttl = token.expires_in.saturating_sub(60).max(1);
        cache.put(&key, &token.access_token, Duration::from_secs(ttl)).await?;
        Ok(token.access_token)
    }

    /// A request authenticated with the access token.
    pub(crate) async fn authorized(&self, request: PendingRequest) -> laravel::Result<PendingRequest> {
        let token = self.access_token().await?;
        Ok(self.options(request)?.token(token))
    }
}
