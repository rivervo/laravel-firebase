# Firebase for Laravel Rust

`laravel-firebase` is a port of [kreait/laravel-firebase](https://github.com/kreait/laravel-firebase) to [Laravel Rust](https://crates.io/crates/laravel-rust). It connects your application to one or more Firebase projects with a service account, and gives you Firebase Cloud Messaging and Firebase Auth.

> [!NOTE]
> This is a community port maintained by [Rivervo](https://github.com/rivervo). It is not an official package of kreait or Jérôme Gamez. It follows kreait/laravel-firebase **7.3.0**: the same configuration and environment variables, the same projects, and the Cloud Messaging and Auth APIs of the Firebase Admin SDK for PHP ([kreait/firebase-php](https://github.com/beste/firebase-php) 8.x) underneath, with Rust naming.

- [Installation](#installation)
- [Configuration](#configuration)
- [Usage](#usage)
    - [Multiple projects](#multiple-projects)
- [Cloud Messaging](#cloud-messaging)
- [Auth](#auth)
- [Errors](#errors)
- [Testing](#testing)
- [Differences from PHP](#differences-from-php)
- [Not yet ported (planned for a later release)](#not-yet-ported-planned-for-a-later-release)
- [License](#license)

## Installation

Add the crate to your application:

```shell
cargo add laravel-firebase
```

Register the service provider in `src/app.rs`:

```rust
use laravel_firebase::FirebaseServiceProvider;

Application::configure()
    .with_providers(|providers| {
        providers.add(FirebaseServiceProvider);
    })
```

The package has no migrations.

## Configuration

Requests to Firebase are authenticated with a service account. If you don't have one yet, generate it as described at <https://firebase.google.com/docs/admin/setup#initialize_the_sdk_in_non-google_environments>, then point `FIREBASE_CREDENTIALS` (or `GOOGLE_APPLICATION_CREDENTIALS`) at the JSON file in `.env`:

```ini
FIREBASE_CREDENTIALS=storage/app/firebase-auth.json
```

A relative path resolves against the application's base path (`APP_BASE_PATH`), an absolute path is used as is, and a value starting with `{` is read as the JSON itself.

The other environment variables of `config/firebase.php` work the same way:

| Variable | Setting |
| --- | --- |
| `FIREBASE_PROJECT` | The default project (`app`). |
| `FIREBASE_CREDENTIALS`, `GOOGLE_APPLICATION_CREDENTIALS` | The `app` project's service account. |
| `FIREBASE_AUTH_TENANT_ID` | The tenant the Auth component works in. |
| `FIREBASE_CACHE_STORE` | The [cache store](https://github.com/laravel/rust-framework/blob/0.x/docs/cache.md) for access tokens and Google's public keys. |
| `FIREBASE_HTTP_CLIENT_PROXY` | A proxy every API request goes through. |
| `FIREBASE_HTTP_CLIENT_TIMEOUT` | The seconds a request may take. |

The settings live in the `FirebaseConfig` section. Instead of editing a published `config/firebase.php`, change it in `with_config`. To give a project the service account as JSON, like PHP's credentials array:

```rust
use laravel_firebase::{Credentials, FirebaseConfig, ProjectConfig};

Application::configure()
    .with_config(|config, _| {
        let firebase = config.section_mut::<FirebaseConfig>();
        firebase.projects.insert(
            "app".into(),
            ProjectConfig::new().credentials(Credentials::Json(serde_json::json!({
                "type": "service_account",
                "project_id": "some-project-123",
                "private_key_id": "123456789",
                "private_key": "-----BEGIN PRIVATE KEY-----\n...\n-----END PRIVATE KEY-----\n",
                "client_email": "firebase-adminsdk-cwiuo@some-project-123.iam.gserviceaccount.com",
                "token_uri": "https://oauth2.googleapis.com/token",
            }))),
        );
    })
```

## Usage

The `Firebase` facade is `laravel_firebase::firebase()`, which returns the `FirebaseProjectManager`. Its `auth()` and `messaging()` use the default project. The default project's components can be injected too:

```rust
use laravel::prelude::*;
use laravel_firebase::{Auth, Messaging};

pub async fn show(auth: Inject<Auth>, messaging: Inject<Messaging>) -> laravel::Result<String> {
    // ...
}

let messaging = laravel_firebase::firebase().await?.messaging()?;
```

### Multiple projects

Add projects to `FirebaseConfig::projects` and pick one by name; `None` is the default project:

```rust
use laravel_firebase::{Credentials, FirebaseConfig, ProjectConfig};

Application::configure()
    .with_config(|config, _| {
        config.section_mut::<FirebaseConfig>().projects.insert(
            "other".into(),
            ProjectConfig::new().credentials(Credentials::String("storage/app/other.json".into())),
        );
    })

let firebase = laravel_firebase::firebase().await?;
let app_auth = firebase.project(None)?.auth()?;
let other_messaging = firebase.project(Some("other"))?.messaging()?;

firebase.set_default_project("other");
```

## Cloud Messaging

Messages are sent through the FCM HTTP v1 API. Build a `CloudMessage` with a target (a registration token, a topic or a condition), a notification, data, and the Android, APNs and Web Push options as FCM's JSON objects:

```rust
use laravel_firebase::{CloudMessage, Notification};
use serde_json::json;

let message = CloudMessage::new()
    .to_token(device_token)?
    .with_notification(Notification::create("Invoice paid", "Thank you!"))
    .with_data([("invoice_id", "42")])
    .with_android_config(json!({ "priority": "high", "notification": { "color": "#f45342" } }))
    .with_apns_config(json!({ "headers": { "apns-priority": "10" }, "payload": { "aps": { "badge": 1 } } }))
    .with_web_push_config(json!({ "fcm_options": { "link": "https://example.com/invoices/42" } }));

let result = messaging.send(&message).await?; // {"name": "projects/…/messages/…"}

messaging.send(&CloudMessage::new().to_topic("news")?).await?;
messaging.send(&CloudMessage::new().to_condition("'news' in topics || 'sports' in topics")?).await?;
messaging.validate(&message).await?; // checked by FCM, not sent
```

Send one message to many devices (up to 500, sent concurrently) and look at the outcome per token:

```rust
let report = messaging.send_multicast(&message, tokens, false).await?;

report.successes().len();
report.unknown_tokens(); // uninstalled apps and expired tokens: remove them
report.invalid_tokens();

let tokens = messaging.validate_registration_tokens(tokens).await?; // valid, unknown, invalid
```

`send_all` sends a list of messages the same way.

Manage topic subscriptions (up to 1,000 tokens per call). The result has each token's outcome per topic, `OK` or the error:

```rust
messaging.subscribe_to_topic("news", tokens.clone()).await?;
messaging.subscribe_to_topics(["news", "sports"], tokens.clone()).await?;
messaging.unsubscribe_from_topic("news", tokens.clone()).await?;
messaging.unsubscribe_from_topics(["news", "sports"], tokens).await?;
```

## Auth

Verify the ID tokens your clients send. The signature is checked against Google's public keys, which are cached as long as Google allows, along with the audience, issuer, expiry, subject and tenant:

```rust
let token = auth.verify_id_token(&id_token, false, 0).await?;
let uid = token.uid();
let email = token.get("email");

// Also refuse tokens of disabled users and tokens issued before revoke_refresh_tokens:
let token = auth.verify_id_token(&id_token, true, 0).await?;
```

The last argument is the clock skew allowed, in seconds.

Create custom tokens for clients to sign in with:

```rust
let mut claims = serde_json::Map::new();
claims.insert("premium".into(), true.into());

let token = auth.create_custom_token("uid-1", claims)?;
let token = auth.create_custom_token_with_ttl("uid-1", serde_json::Map::new(), 600)?;
```

Manage users:

```rust
use laravel_firebase::UserProperties;

let user = auth
    .create_user(UserProperties::new().email("taylor@example.com").password("secret123"))
    .await?;

let user = auth.get_user(&user.uid).await?;
let user = auth.get_user_by_email("taylor@example.com").await?;
let user = auth.get_user_by_phone_number("+15555550100").await?;

auth.update_user(&user.uid, UserProperties::new().display_name("Taylor").disabled(true)).await?;
auth.set_custom_user_claims(&user.uid, claims).await?;
auth.revoke_refresh_tokens(&user.uid).await?;
auth.delete_user(&user.uid).await?;
```

With `FIREBASE_AUTH_TENANT_ID` set, users are managed in that tenant, ID tokens must belong to it, and custom tokens are issued for it.

## Errors

Failures are `FirebaseError` values, named after firebase-php's exceptions: `InvalidArgument`, Cloud Messaging's `InvalidMessage`, `AuthenticationError`, `NotFound`, `QuotaExceeded`, `ServerError`, `ServerUnavailable` and `MessagingError`, and Auth's `UserNotFound`, `EmailExists`, `PhoneNumberExists`, `FailedToVerifyToken`, `RevokedIdToken`, `UserDisabled` and `AuthError`. Find one on a `laravel::Error` with `downcast_ref`:

```rust
use laravel_firebase::FirebaseError;

if let Err(error) = messaging.send(&message).await {
    if let Some(FirebaseError::NotFound(_)) = error.downcast_ref::<FirebaseError>() {
        // forget the token
    }
}
```

## Testing

Every request goes through the framework's HTTP client, so `client::fake()` intercepts it. Fake Google's token endpoint along with the API you call:

```rust
use laravel::http::client;
use serde_json::json;

let http = client::fake()
    .with("oauth2.googleapis.com/token", json!({ "access_token": "token", "expires_in": 3600 }))
    .with("fcm.googleapis.com/*", json!({ "name": "projects/app/messages/1" }));

// ... send a notification ...

http.assert_sent(|request| request.data()["message"]["token"] == "device-token");
```

The package's own tests run against fakes only:

```shell
cargo test
```

## Differences from PHP

- **Rust naming and explicit arguments**: `getDefaultProject()` is `default_project()`, `verifyIdToken($token, $checkIfRevoked, $leeway)` is `verify_id_token(&token, check_if_revoked, leeway)`, `sendMulticast(..., $validateOnly)` takes `validate_only`, and a custom token's time to live is `create_custom_token_with_ttl`. User properties are the `UserProperties` builder instead of an array.
- **Errors instead of exceptions**: `FirebaseError` variants, as listed in [Errors](#errors).
- **Messages**: Android, APNs and Web Push options and FCM options are given as FCM's JSON objects (`serde_json::Value`), not as `AndroidConfig`/`ApnsConfig`/`WebPushConfig` objects. Data values are strings, as FCM requires.
- **Dates** on `UserRecord` (`metadata.created_at`, `metadata.last_login_at`, `tokens_valid_after_time`) are Unix timestamps in seconds instead of `DateTimeImmutable`.
- **`FIREBASE_CACHE_STORE`** defaults to the application's default cache store: PHP's default, `file`, is not a Laravel Rust store.
- **`set_default_project`** changes the manager's default, not the configuration.
- **Proxy and timeout** are applied per request; Guzzle middlewares have no counterpart.

## Not yet ported (planned for a later release)

- **Realtime Database**, **Cloud Firestore**, **Cloud Storage**, **Remote Config**, **App Check** and **Dynamic Links** (`database()`, `firestore()`, `storage()`, `remoteConfig()`, `appCheck()`), with their settings (`FIREBASE_DATABASE_URL`, `auth_variable_override`, `FIREBASE_STORAGE_DEFAULT_BUCKET`, `firestore.database`).
- **Credential auto-discovery** without `FIREBASE_CREDENTIALS`/`GOOGLE_APPLICATION_CREDENTIALS`: Google's well-known file and the GCE/Cloud Run metadata server.
- **HTTP logging** to log channels (`FIREBASE_HTTP_LOG_CHANNEL`, `FIREBASE_HTTP_DEBUG_LOG_CHANNEL`) and `guzzle_middlewares`.
- **Cloud Messaging**: `getAppInstance()`, `unsubscribeFromAllTopics()`, typed `AndroidConfig`/`ApnsConfig`/`WebPushConfig` builders, `withHighestPossiblePriority()`/`withDefaultSounds()` and the other message helpers.
- **Auth**: listing and importing users, deleting several users, session cookies, email action links (password reset, verification, sign-in), sign-in as a user (`signIn*`), disabling and enabling users with dedicated methods, MFA and provider linking/unlinking, removing attributes on update, tenant management, and the Auth emulator (`FIREBASE_AUTH_EMULATOR_HOST`).
- **A notification channel** for Cloud Messaging: kreait/laravel-firebase 7.3.0 doesn't have one (it comes from the separate laravel-notification-channels/fcm package).

## License

Firebase for Laravel Rust is open-sourced software licensed under the [MIT license](LICENSE.md). kreait/laravel-firebase is © Jérôme Gamez.
