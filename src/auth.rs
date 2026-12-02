//! Auth: firebase-php's `Auth`, on the Identity Toolkit API and Google's public keys.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use laravel::http::client::{self, Response};
use serde_json::{Map, Value, json};

use crate::credentials::{GoogleClient, now};
use crate::error::FirebaseError;

const IDENTITY_TOOLKIT_URL: &str = "https://identitytoolkit.googleapis.com/v1/projects";
/// Where Google publishes the certificates that sign ID tokens.
const ID_TOKEN_KEYS_URL: &str =
    "https://www.googleapis.com/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com";
/// The audience of custom tokens.
const CUSTOM_TOKEN_AUDIENCE: &str =
    "https://identitytoolkit.googleapis.com/google.identity.identitytoolkit.v1.IdentityToolkit";
const KEYS_CACHE_KEY: &str = "laravel-firebase.id_token_keys";

/// A verified Firebase ID token: what `verifyIdToken()` returns.
#[derive(Debug, Clone, PartialEq)]
pub struct VerifiedIdToken {
    claims: Map<String, Value>,
}

impl VerifiedIdToken {
    /// The user's uid: the `sub` claim.
    pub fn uid(&self) -> &str {
        self.claims.get("sub").and_then(Value::as_str).unwrap_or_default()
    }

    /// A claim, such as `email` or a custom claim.
    pub fn get(&self, claim: &str) -> Option<&Value> {
        self.claims.get(claim)
    }

    /// Every claim.
    pub fn claims(&self) -> &Map<String, Value> {
        &self.claims
    }
}

/// When a user was created and last signed in: `UserMetaData`. Unix timestamps in seconds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct UserMetadata {
    /// `createdAt`.
    pub created_at: Option<i64>,
    /// `lastLoginAt`.
    pub last_login_at: Option<i64>,
}

/// A user: `UserRecord`.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct UserRecord {
    /// `uid`.
    pub uid: String,
    /// `email`.
    pub email: Option<String>,
    /// `emailVerified`.
    pub email_verified: bool,
    /// `displayName`.
    pub display_name: Option<String>,
    /// `photoUrl`.
    pub photo_url: Option<String>,
    /// `phoneNumber`.
    pub phone_number: Option<String>,
    /// `disabled`.
    pub disabled: bool,
    /// `metadata`.
    pub metadata: UserMetadata,
    /// The sign-in providers' data, as Google returns it: `providerData`.
    pub provider_data: Vec<Value>,
    /// `customClaims`.
    pub custom_claims: Map<String, Value>,
    /// Tokens issued before this Unix timestamp are revoked: `tokensValidAfterTime`.
    pub tokens_valid_after_time: Option<i64>,
    /// `tenantId`.
    pub tenant_id: Option<String>,
}

impl UserRecord {
    /// Reads a user from the Identity Toolkit's `UserInfo`: `UserRecord::fromResponseData()`.
    fn from_response(data: &Value) -> Self {
        let string = |key: &str| data[key].as_str().map(str::to_owned);
        let number = |key: &str| {
            data[key]
                .as_str()
                .and_then(|value| value.parse::<i64>().ok())
                .or_else(|| data[key].as_i64())
        };
        Self {
            uid: string("localId").unwrap_or_default(),
            email: string("email"),
            email_verified: data["emailVerified"].as_bool().unwrap_or(false),
            display_name: string("displayName"),
            photo_url: string("photoUrl"),
            phone_number: string("phoneNumber"),
            disabled: data["disabled"].as_bool().unwrap_or(false),
            metadata: UserMetadata {
                created_at: number("createdAt").map(|ms| ms / 1000),
                last_login_at: number("lastLoginAt").map(|ms| ms / 1000),
            },
            provider_data: data["providerUserInfo"].as_array().cloned().unwrap_or_default(),
            custom_claims: data["customAttributes"]
                .as_str()
                .and_then(|claims| serde_json::from_str(claims).ok())
                .unwrap_or_default(),
            tokens_valid_after_time: number("validSince"),
            tenant_id: string("tenantId"),
        }
    }
}

/// The properties to create or update a user with: PHP's property arrays.
///
/// ```ignore
/// let user = auth
///     .create_user(UserProperties::new().email("taylor@example.com").password("secret123"))
///     .await?;
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct UserProperties {
    /// `uid`.
    pub uid: Option<String>,
    /// `email`.
    pub email: Option<String>,
    /// `emailVerified`.
    pub email_verified: Option<bool>,
    /// `displayName`.
    pub display_name: Option<String>,
    /// `photoUrl`.
    pub photo_url: Option<String>,
    /// `phoneNumber`.
    pub phone_number: Option<String>,
    /// `password`.
    pub password: Option<String>,
    /// `disabled`.
    pub disabled: Option<bool>,
}

macro_rules! setters {
    ($($field:ident: $type:ty),* $(,)?) => {
        $(
            #[doc = concat!("Sets `", stringify!($field), "`.")]
            #[must_use]
            pub fn $field(mut self, value: impl Into<$type>) -> Self {
                self.$field = Some(value.into());
                self
            }
        )*
    };
}

impl UserProperties {
    /// No properties.
    pub fn new() -> Self {
        Self::default()
    }

    setters!(
        uid: String,
        email: String,
        email_verified: bool,
        display_name: String,
        photo_url: String,
        phone_number: String,
        password: String,
        disabled: bool,
    );

    /// The request body, as `CreateUser` and `UpdateUser` send it. Updates name `disabled`
    /// `disableUser`.
    fn to_json(&self, update: bool) -> Map<String, Value> {
        let mut json = Map::new();
        let mut set = |key: &str, value: Option<Value>| {
            if let Some(value) = value {
                json.insert(key.into(), value);
            }
        };
        set("localId", self.uid.clone().map(Into::into));
        set("email", self.email.clone().map(Into::into));
        set("emailVerified", self.email_verified.map(Into::into));
        set("displayName", self.display_name.clone().map(Into::into));
        set("photoUrl", self.photo_url.clone().map(Into::into));
        set("phoneNumber", self.phone_number.clone().map(Into::into));
        set("password", self.password.clone().map(Into::into));
        set(
            if update { "disableUser" } else { "disabled" },
            self.disabled.map(Into::into),
        );
        json
    }
}

/// Firebase Auth: firebase-php's `Auth`. Resolve it with `Inject<Auth>` for the default project,
/// or from [`FirebaseProject::auth`](crate::FirebaseProject::auth).
#[derive(Debug, Clone)]
pub struct Auth {
    client: Arc<GoogleClient>,
}

impl Auth {
    pub(crate) fn new(client: Arc<GoogleClient>) -> Self {
        Self { client }
    }

    fn project_id(&self) -> &str {
        &self.client.service_account.project_id
    }

    fn tenant_id(&self) -> Option<&str> {
        self.client.config.auth.tenant_id.as_deref()
    }

    fn url(&self, path: &str) -> String {
        match self.tenant_id() {
            Some(tenant) => format!("{IDENTITY_TOOLKIT_URL}/{}/tenants/{tenant}/{path}", self.project_id()),
            None => format!("{IDENTITY_TOOLKIT_URL}/{}/{path}", self.project_id()),
        }
    }

    async fn post(&self, path: &str, body: Value) -> laravel::Result<Value> {
        let request = self.client.authorized(client::post(self.url(path))).await?;
        let response = request.json(body).await?;
        if !response.successful() {
            return Err(auth_error(&response).into());
        }
        Ok(response.json()?)
    }

    /// Creates a custom token for a client to sign in with, valid for an hour:
    /// `createCustomToken()`. `claims` become the token's `claims`, readable in security rules.
    ///
    /// # Errors
    ///
    /// Fails when the uid is empty or the service account's key can't sign.
    pub fn create_custom_token(&self, uid: &str, claims: Map<String, Value>) -> laravel::Result<String> {
        self.create_custom_token_with_ttl(uid, claims, 3600)
    }

    /// Creates a custom token valid for `ttl` seconds, at most an hour: `createCustomToken()`
    /// with a time to live.
    ///
    /// # Errors
    ///
    /// Fails when the uid is empty, the time to live isn't between 1 and 3600 seconds, or the
    /// service account's key can't sign.
    pub fn create_custom_token_with_ttl(
        &self,
        uid: &str,
        claims: Map<String, Value>,
        ttl: u64,
    ) -> laravel::Result<String> {
        if uid.trim().is_empty() {
            return Err(FirebaseError::InvalidArgument("The uid must not be empty".into()).into());
        }
        if !(1..=3600).contains(&ttl) {
            return Err(
                FirebaseError::InvalidArgument("The time to live must be between 1 and 3600 seconds".into()).into(),
            );
        }
        let now = now();
        let email = &self.client.service_account.client_email;
        let mut payload = json!({
            "iss": email,
            "sub": email,
            "aud": CUSTOM_TOKEN_AUDIENCE,
            "iat": now,
            "exp": now + ttl,
            "uid": uid,
        });
        if !claims.is_empty() {
            payload["claims"] = Value::Object(claims);
        }
        if let Some(tenant) = self.tenant_id() {
            payload["tenant_id"] = tenant.into();
        }
        Ok(self.client.service_account.sign(&payload)?)
    }

    /// Google's certificates that sign ID tokens, by key ID, cached as long as Google's
    /// `Cache-Control` allows.
    async fn id_token_keys(&self) -> laravel::Result<HashMap<String, String>> {
        let cache = self.client.cache()?;
        if let Some(keys) = cache.get::<HashMap<String, String>>(KEYS_CACHE_KEY).await? {
            return Ok(keys);
        }
        let response = self.client.options(client::get(ID_TOKEN_KEYS_URL))?.await?;
        if !response.successful() {
            return Err(FirebaseError::FailedToVerifyToken(format!(
                "Unable to fetch Google's public keys: HTTP {}",
                response.status()
            ))
            .into());
        }
        let keys: HashMap<String, String> = response.json()?;
        let max_age = response
            .header("cache-control")
            .and_then(|header| {
                header
                    .split(',')
                    .find_map(|directive| directive.trim().strip_prefix("max-age="))
                    .and_then(|seconds| seconds.parse::<u64>().ok())
            })
            .unwrap_or(3600);
        if max_age > 0 {
            cache.put(KEYS_CACHE_KEY, &keys, Duration::from_secs(max_age)).await?;
        }
        Ok(keys)
    }

    /// Verifies a Firebase ID token against Google's public keys: `verifyIdToken()`. With
    /// `check_if_revoked`, the user is looked up too, and the token is refused when the user is
    /// disabled or their tokens were revoked after it was issued. `leeway` is the clock skew, in
    /// seconds, allowed on the token's times.
    ///
    /// # Errors
    ///
    /// [`FirebaseError::FailedToVerifyToken`] when the token is invalid, expired, issued for
    /// another project or tenant, or signed by an unknown key; [`FirebaseError::RevokedIdToken`]
    /// and [`FirebaseError::UserDisabled`] when the revocation check refuses it.
    pub async fn verify_id_token(
        &self,
        token: &str,
        check_if_revoked: bool,
        leeway: u64,
    ) -> laravel::Result<VerifiedIdToken> {
        let failed = |reason: String| {
            FirebaseError::FailedToVerifyToken(format!("The value '{token}' is not a verified ID token:\n- {reason}"))
        };

        let header = jsonwebtoken::decode_header(token).map_err(|error| failed(error.to_string()))?;
        if header.alg != Algorithm::RS256 {
            return Err(failed(format!("The token is signed with {:?}, not RS256", header.alg)).into());
        }
        let kid = header
            .kid
            .ok_or_else(|| failed("The token has no key ID (kid)".into()))?;
        let keys = self.id_token_keys().await?;
        let certificate = keys
            .get(&kid)
            .ok_or_else(|| failed(format!("No public key matching the key ID '{kid}' was found")))?;
        let key = DecodingKey::from_rsa_pem(certificate.as_bytes()).map_err(|error| failed(error.to_string()))?;

        let project_id = self.project_id();
        let mut validation = Validation::new(Algorithm::RS256);
        validation.leeway = leeway;
        validation.set_audience(&[project_id]);
        validation.set_issuer(&[format!("https://securetoken.google.com/{project_id}")]);
        validation.set_required_spec_claims(&["exp", "iat", "aud", "iss", "sub"]);
        let claims = jsonwebtoken::decode::<Map<String, Value>>(token, &key, &validation)
            .map_err(|error| failed(error.to_string()))?
            .claims;

        let now = now();
        if claims.get("sub").and_then(Value::as_str).is_none_or(str::is_empty) {
            return Err(failed("The token has no subject (sub)".into()).into());
        }
        for claim in ["iat", "auth_time"] {
            let time = claims.get(claim).and_then(Value::as_u64);
            if claim == "auth_time" && time.is_none() {
                return Err(failed("The token has no authentication time (auth_time)".into()).into());
            }
            if time.is_some_and(|time| time > now + leeway) {
                return Err(failed(format!("The token's {claim} is in the future")).into());
            }
        }
        if let Some(tenant) = self.tenant_id() {
            let token_tenant = claims.get("firebase").and_then(|firebase| firebase["tenant"].as_str());
            if token_tenant != Some(tenant) {
                return Err(failed(format!("The token's tenant doesn't match the tenant '{tenant}'")).into());
            }
        }

        let token = VerifiedIdToken { claims };
        if check_if_revoked {
            let user = self.get_user(token.uid()).await?;
            if user.disabled {
                return Err(FirebaseError::UserDisabled.into());
            }
            let auth_time = token.get("auth_time").and_then(Value::as_i64).unwrap_or_default();
            if user
                .tokens_valid_after_time
                .is_some_and(|valid_since| auth_time < valid_since)
            {
                return Err(FirebaseError::RevokedIdToken.into());
            }
        }
        Ok(token)
    }

    async fn lookup(&self, field: &str, value: &str) -> laravel::Result<UserRecord> {
        let body = self.post("accounts:lookup", json!({ field: [value] })).await?;
        match body["users"].as_array().and_then(|users| users.first()) {
            Some(user) => Ok(UserRecord::from_response(user)),
            None => Err(FirebaseError::UserNotFound(format!("No user with {field} '{value}' found.")).into()),
        }
    }

    /// The user with the uid: `getUser()`.
    ///
    /// # Errors
    ///
    /// [`FirebaseError::UserNotFound`] when no user has it.
    pub async fn get_user(&self, uid: &str) -> laravel::Result<UserRecord> {
        self.lookup("localId", uid).await
    }

    /// The user with the email address: `getUserByEmail()`.
    ///
    /// # Errors
    ///
    /// [`FirebaseError::UserNotFound`] when no user has it.
    pub async fn get_user_by_email(&self, email: &str) -> laravel::Result<UserRecord> {
        self.lookup("email", email).await
    }

    /// The user with the phone number: `getUserByPhoneNumber()`.
    ///
    /// # Errors
    ///
    /// [`FirebaseError::UserNotFound`] when no user has it.
    pub async fn get_user_by_phone_number(&self, phone_number: &str) -> laravel::Result<UserRecord> {
        self.lookup("phoneNumber", phone_number).await
    }

    /// Creates a user, returning it as stored: `createUser()`.
    ///
    /// # Errors
    ///
    /// [`FirebaseError::EmailExists`], [`FirebaseError::PhoneNumberExists`] or
    /// [`FirebaseError::AuthError`] when Firebase refuses it.
    pub async fn create_user(&self, properties: UserProperties) -> laravel::Result<UserRecord> {
        let body = self.post("accounts", Value::Object(properties.to_json(false))).await?;
        let uid = body["localId"].as_str().unwrap_or_default().to_owned();
        self.get_user(&uid).await
    }

    /// Updates a user, returning it as stored: `updateUser()`.
    ///
    /// # Errors
    ///
    /// [`FirebaseError::UserNotFound`] and the errors of [`create_user`](Self::create_user).
    pub async fn update_user(&self, uid: &str, properties: UserProperties) -> laravel::Result<UserRecord> {
        let mut body = properties.to_json(true);
        body.insert("localId".into(), uid.into());
        self.post("accounts:update", Value::Object(body)).await?;
        self.get_user(uid).await
    }

    /// Replaces a user's custom claims; an empty map removes them: `setCustomUserClaims()`.
    ///
    /// # Errors
    ///
    /// [`FirebaseError::UserNotFound`] when no user has the uid.
    pub async fn set_custom_user_claims(&self, uid: &str, claims: Map<String, Value>) -> laravel::Result<()> {
        let claims = serde_json::to_string(&claims)?;
        self.post("accounts:update", json!({ "localId": uid, "customAttributes": claims }))
            .await?;
        Ok(())
    }

    /// Revokes the user's refresh tokens, so ID tokens issued before now fail the revocation
    /// check: `revokeRefreshTokens()`.
    ///
    /// # Errors
    ///
    /// [`FirebaseError::UserNotFound`] when no user has the uid.
    pub async fn revoke_refresh_tokens(&self, uid: &str) -> laravel::Result<()> {
        self.post(
            "accounts:update",
            json!({ "localId": uid, "validSince": now().to_string() }),
        )
        .await?;
        Ok(())
    }

    /// Deletes a user: `deleteUser()`.
    ///
    /// # Errors
    ///
    /// [`FirebaseError::UserNotFound`] when no user has the uid.
    pub async fn delete_user(&self, uid: &str) -> laravel::Result<()> {
        self.post("accounts:delete", json!({ "localId": uid })).await?;
        Ok(())
    }
}

/// The error of a refused Identity Toolkit request: `AuthApiExceptionConverter`.
fn auth_error(response: &Response) -> FirebaseError {
    let body: Value = serde_json::from_str(&response.text()).unwrap_or(Value::Null);
    let message = body["error"]["message"]
        .as_str()
        .map_or_else(|| response.text().into_owned(), str::to_owned);
    let code = message.split([' ', ':']).next().unwrap_or_default();
    match code {
        "USER_NOT_FOUND" => FirebaseError::UserNotFound(message),
        "EMAIL_EXISTS" | "DUPLICATE_EMAIL" => FirebaseError::EmailExists(message),
        "PHONE_NUMBER_EXISTS" => FirebaseError::PhoneNumberExists(message),
        "USER_DISABLED" => FirebaseError::UserDisabled,
        _ => FirebaseError::AuthError(message),
    }
}
