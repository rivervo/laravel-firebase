//! The project manager (ported from `FirebaseProjectManagerTest` and `ServiceProviderTest`), Cloud
//! Messaging and Auth, against Google's APIs faked with the framework's HTTP client fake. No real
//! Firebase project is used.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use laravel::http::client::{self, Request};
use laravel::testing::prelude::*;
use laravel_firebase::{
    Auth, CloudMessage, Credentials, FirebaseConfig, FirebaseError, FirebaseProjectManager, FirebaseServiceProvider,
    Messaging, Notification, ProjectConfig, UserProperties,
};
use serde_json::{Map, Value, json};

const KEY: &str = include_str!("fixtures/key.pem");
const CERT: &str = include_str!("fixtures/cert.pem");
const FCM_SEND: &str = "https://fcm.googleapis.com/v1/projects/project/messages:send";

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("FIREBASE_CREDENTIALS", "tests/fixtures/service_account.json")])
        .with_providers(|providers| {
            providers.add(FirebaseServiceProvider);
        })
        .with_config(|config, _| {
            let firebase = config.section_mut::<FirebaseConfig>();
            firebase.projects.insert(
                "other".into(),
                ProjectConfig::new().credentials(Credentials::String(format!(
                    "{}/tests/fixtures/another_service_account.json",
                    env!("CARGO_MANIFEST_DIR")
                ))),
            );
            firebase.projects.insert(
                "broken".into(),
                ProjectConfig::new().credentials(Credentials::String("tests/fixtures/broken.json".into())),
            );
            firebase.projects.insert(
                "tenant".into(),
                ProjectConfig::new()
                    .credentials(Credentials::String("tests/fixtures/service_account.json".into()))
                    .tenant_id("tenant-1"),
            );
        })
        .create()
}

async fn manager() -> Inject<FirebaseProjectManager> {
    laravel_firebase::firebase().await.unwrap()
}

fn firebase_error(error: &laravel::Error) -> &FirebaseError {
    error.downcast_ref::<FirebaseError>().expect("a FirebaseError")
}

/// Fakes Google's token endpoint, counting the access tokens it hands out.
fn token_endpoint(counter: Arc<AtomicUsize>) -> impl Fn(&Request) -> client::FakeResponse + Send + Sync + 'static {
    move |request: &Request| {
        let assertion = request.data()["assertion"].as_str().unwrap_or_default().to_owned();
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_audience(&["https://oauth2.googleapis.com/token"]);
        let claims = jsonwebtoken::decode::<Map<String, Value>>(
            &assertion,
            &DecodingKey::from_rsa_pem(CERT.as_bytes()).unwrap(),
            &validation,
        )
        .expect("the assertion is signed with the service account's key")
        .claims;
        assert_eq!(claims["iss"], "client@project.iam.gserviceaccount.com");
        assert!(claims["scope"].as_str().unwrap().contains("firebase.messaging"));
        assert_eq!(
            request.data()["grant_type"],
            "urn:ietf:params:oauth:grant-type:jwt-bearer"
        );
        let n = counter.fetch_add(1, Ordering::SeqCst) + 1;
        client::response()
            .json(json!({ "access_token": format!("token-{n}"), "expires_in": 3599, "token_type": "Bearer" }))
    }
}

// --- FirebaseProjectManagerTest / ServiceProviderTest -------------------------------------------

#[laravel::test(app = create)]
async fn a_project_configuration_has_to_exist(_app: Application) {
    let error = manager().await.project(Some("undefined")).unwrap_err();
    assert_eq!(
        error,
        FirebaseError::InvalidArgument("Firebase project [undefined] not configured.".into())
    );
}

#[laravel::test(app = create)]
async fn a_default_project_can_be_set(_app: Application) {
    let manager = manager().await;
    assert_eq!(manager.default_project(), "app");

    manager.set_default_project("undefined");

    assert!(
        matches!(manager.project(None), Err(FirebaseError::InvalidArgument(message)) if message.contains("undefined"))
    );
}

#[laravel::test(app = create)]
async fn calls_are_passed_to_the_default_project(_app: Application) {
    let manager = manager().await;
    assert_eq!(manager.project(None).unwrap().project_id(), Some("project"));
    assert!(manager.auth().is_ok());
    assert!(manager.messaging().is_ok());
}

#[laravel::test(app = create)]
async fn several_projects_can_be_configured(_app: Application) {
    let project = manager().await.project(Some("other")).unwrap();
    assert_eq!(project.name(), "other");
    assert_eq!(project.project_id(), Some("another-project"));
}

#[laravel::test(app = create)]
async fn credentials_can_be_configured_using_a_json_file(_app: Application) {
    let error = manager().await.project(Some("broken")).unwrap_err();
    assert!(matches!(error, FirebaseError::InvalidArgument(_)));
}

#[test]
fn credentials_can_be_configured_using_an_array_or_a_json_string() {
    let json: Value = serde_json::from_str(include_str!("fixtures/service_account.json")).unwrap();
    let mut without_key = json.clone();
    without_key.as_object_mut().unwrap().remove("private_key");

    let config = FirebaseConfig {
        default: "array".into(),
        projects: [
            (
                "array".to_owned(),
                ProjectConfig::new().credentials(Credentials::Json(json.clone())),
            ),
            (
                "string".to_owned(),
                ProjectConfig::new().credentials(Credentials::String(json.to_string())),
            ),
            (
                "missing".to_owned(),
                ProjectConfig::new().credentials(Credentials::Json(without_key)),
            ),
            ("none".to_owned(), ProjectConfig::new()),
        ]
        .into(),
    };
    let manager = FirebaseProjectManager::new(config, env!("CARGO_MANIFEST_DIR"));

    assert_eq!(manager.project(None).unwrap().project_id(), Some("project"));
    assert_eq!(manager.project(Some("string")).unwrap().project_id(), Some("project"));
    assert!(
        matches!(manager.project(Some("missing")), Err(FirebaseError::InvalidArgument(message)) if message.contains("private_key"))
    );
    assert!(manager.project(Some("none")).unwrap().auth().is_err());
}

#[laravel::test(app = create)]
async fn it_provides_components(app: Application) {
    app.resolve::<Auth>().await;
    app.resolve::<Messaging>().await;
}

// --- Cloud Messaging ------------------------------------------------------------------------------

#[laravel::test(app = create)]
async fn messages_are_sent_with_a_cached_access_token(_app: Application) -> laravel::Result<()> {
    let tokens = Arc::new(AtomicUsize::new(0));
    let http = client::fake()
        .with("oauth2.googleapis.com/token", token_endpoint(tokens.clone()))
        .with("fcm.googleapis.com/*", json!({ "name": "projects/project/messages/1" }));

    let messaging = manager().await.messaging()?;
    let message = CloudMessage::new()
        .to_token("device-token")?
        .with_notification(Notification::create("Title", "Body").with_image_url("https://example.com/a.png"))
        .with_data([("invoice_id", "42")])
        .with_android_config(json!({ "priority": "high" }))
        .with_apns_config(json!({ "headers": { "apns-priority": "10" } }))
        .with_web_push_config(json!({ "fcm_options": { "link": "https://example.com" } }))
        .with_fcm_options(json!({ "analytics_label": "label" }));

    let result = messaging.send(&message).await?;
    messaging.send(&message).await?;

    assert_eq!(result["name"], "projects/project/messages/1");
    assert_eq!(tokens.load(Ordering::SeqCst), 1, "the access token is cached");
    http.assert_sent(|request| {
        request.url() == FCM_SEND
            && request.has_header("authorization", "Bearer token-1")
            && request.data()
                == json!({ "message": {
                    "token": "device-token",
                    "notification": { "title": "Title", "body": "Body", "image": "https://example.com/a.png" },
                    "data": { "invoice_id": "42" },
                    "android": { "priority": "high" },
                    "apns": { "headers": { "apns-priority": "10" } },
                    "webpush": { "fcm_options": { "link": "https://example.com" } },
                    "fcm_options": { "analytics_label": "label" },
                } })
    });
    Ok(())
}

#[laravel::test(app = create)]
async fn messages_go_to_topics_and_conditions_and_can_be_validated(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "oauth2.googleapis.com/token",
            json!({ "access_token": "t", "expires_in": 3600 }),
        )
        .with("fcm.googleapis.com/*", json!({ "name": "projects/project/messages/1" }));
    let messaging = manager().await.messaging()?;

    messaging.send(&CloudMessage::new().to_topic("/topics/news")?).await?;
    messaging
        .validate(&CloudMessage::new().to_condition("\"a\" in topics && 'b' in topics")?)
        .await?;

    http.assert_sent(|request| request.data() == json!({ "message": { "topic": "news" } }));
    http.assert_sent(|request| {
        request.data() == json!({ "message": { "condition": "'a' in topics && 'b' in topics" }, "validate_only": true })
    });

    assert!(CloudMessage::new().to_topic("invalid topic").is_err());
    let error = messaging.send(&CloudMessage::new()).await.unwrap_err();
    assert!(matches!(firebase_error(&error), FirebaseError::InvalidArgument(_)));
    Ok(())
}

#[laravel::test(app = create)]
async fn fcm_errors_become_messaging_errors(_app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "oauth2.googleapis.com/token",
            json!({ "access_token": "t", "expires_in": 3600 }),
        )
        .with(
            "fcm.googleapis.com/*",
            client::response().status(404).json(json!({ "error": {
                "code": 404, "message": "Requested entity was not found.", "status": "NOT_FOUND"
            } })),
        );
    let messaging = manager().await.messaging()?;

    let error = messaging
        .send(&CloudMessage::new().to_token("gone")?)
        .await
        .unwrap_err();

    assert_eq!(
        firebase_error(&error),
        &FirebaseError::NotFound("Requested entity was not found.".into())
    );
    Ok(())
}

fn fcm_by_token(request: &Request) -> client::FakeResponse {
    let status = match request.data()["message"]["token"].as_str() {
        Some("unknown") => 404,
        Some("invalid") => 400,
        _ => 200,
    };
    if status == 200 {
        client::response().json(json!({ "name": "projects/project/messages/1" }))
    } else {
        client::response()
            .status(status)
            .json(json!({ "error": { "code": status, "message": "refused" } }))
    }
}

#[laravel::test(app = create)]
async fn multicast_messages_report_each_token(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "oauth2.googleapis.com/token",
            json!({ "access_token": "t", "expires_in": 3600 }),
        )
        .with("fcm.googleapis.com/*", fcm_by_token);
    let messaging = manager().await.messaging()?;
    let message = CloudMessage::new().with_notification(Notification::create("Hi", "There"));

    let report = messaging
        .send_multicast(&message, ["ok", "unknown", "invalid"], false)
        .await?;

    assert_eq!(report.count(), 3);
    assert_eq!(report.successes().len(), 1);
    assert!(report.has_failures());
    assert_eq!(report.valid_tokens(), ["ok"]);
    assert_eq!(report.unknown_tokens(), ["unknown"]);
    assert_eq!(report.invalid_tokens(), ["invalid"]);
    http.assert_sent_count(4); // the access token, then a message to each token

    let validation = messaging
        .validate_registration_tokens(["ok", "unknown", "invalid"])
        .await?;
    assert_eq!(validation.valid, ["ok"]);
    assert_eq!(validation.unknown, ["unknown"]);
    assert_eq!(validation.invalid, ["invalid"]);
    http.assert_sent(|request| request.data()["validate_only"] == true);

    let too_many = messaging.send_multicast(&message, vec!["t"; 501], false).await;
    assert!(too_many.is_err());
    Ok(())
}

#[laravel::test(app = create)]
async fn tokens_are_subscribed_and_unsubscribed_from_topics(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "oauth2.googleapis.com/token",
            json!({ "access_token": "t", "expires_in": 3600 }),
        )
        .with(
            "iid.googleapis.com/*",
            json!({ "results": [{}, { "error": "NOT_FOUND" }] }),
        );
    let messaging = manager().await.messaging()?;

    let result = messaging.subscribe_to_topic("news", ["a", "b"]).await?;
    assert_eq!(result["news"]["a"], "OK");
    assert_eq!(result["news"]["b"], "NOT_FOUND");
    http.assert_sent(|request| {
        request.url() == "https://iid.googleapis.com/iid/v1:batchAdd"
            && request.has_header("access_token_auth", "true")
            && request.data() == json!({ "to": "/topics/news", "registration_tokens": ["a", "b"] })
    });

    let result = messaging
        .unsubscribe_from_topics(["news", "sports"], ["a", "b"])
        .await?;
    assert_eq!(result.len(), 2);
    http.assert_sent(|request| {
        request.url() == "https://iid.googleapis.com/iid/v1:batchRemove" && request.data()["to"] == "/topics/sports"
    });
    Ok(())
}

// --- Auth -----------------------------------------------------------------------------------------

fn id_token(claims: Value, kid: &str) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(kid.into());
    jsonwebtoken::encode(&header, &claims, &EncodingKey::from_rsa_pem(KEY.as_bytes()).unwrap()).unwrap()
}

fn claims(overrides: Value) -> Value {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut claims = json!({
        "iss": "https://securetoken.google.com/project",
        "aud": "project",
        "sub": "uid-1",
        "iat": now - 10,
        "auth_time": now - 10,
        "exp": now + 3600,
        "email": "taylor@example.com",
    });
    for (key, value) in overrides.as_object().unwrap() {
        claims[key] = value.clone();
    }
    claims
}

fn keys_endpoint() -> client::FakeResponse {
    client::response()
        .header("cache-control", "public, max-age=19000, must-revalidate")
        .json(json!({ "kid-1": CERT }))
}

#[laravel::test(app = create)]
async fn id_tokens_are_verified_against_googles_cached_keys(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("www.googleapis.com/robot/*", |_: &Request| keys_endpoint());
    let auth = manager().await.auth()?;

    let token = auth
        .verify_id_token(&id_token(claims(json!({})), "kid-1"), false, 0)
        .await?;
    assert_eq!(token.uid(), "uid-1");
    assert_eq!(token.get("email"), Some(&json!("taylor@example.com")));

    let refused = [
        id_token(claims(json!({ "aud": "another-project" })), "kid-1"),
        id_token(
            claims(json!({ "iss": "https://securetoken.google.com/another-project" })),
            "kid-1",
        ),
        id_token(claims(json!({ "exp": 1000 })), "kid-1"),
        id_token(claims(json!({ "sub": "" })), "kid-1"),
        id_token(claims(json!({ "auth_time": 9_999_999_999u64 })), "kid-1"),
        id_token(claims(json!({})), "unknown-kid"),
        "not-a-token".to_owned(),
    ];
    for token in refused {
        let error = auth.verify_id_token(&token, false, 0).await.unwrap_err();
        assert!(
            matches!(firebase_error(&error), FirebaseError::FailedToVerifyToken(_)),
            "{error}"
        );
    }

    http.assert_sent_count(1); // the keys are cached
    Ok(())
}

#[laravel::test(app = create)]
async fn revoked_id_tokens_are_refused_when_checked(_app: Application) -> laravel::Result<()> {
    let token = claims(json!({}));
    let valid_since = token["auth_time"].as_u64().unwrap() + 5;
    let _http = client::fake()
        .with("www.googleapis.com/robot/*", |_: &Request| keys_endpoint())
        .with(
            "oauth2.googleapis.com/token",
            json!({ "access_token": "t", "expires_in": 3600 }),
        )
        .with(
            "identitytoolkit.googleapis.com/*",
            json!({ "users": [{ "localId": "uid-1", "validSince": valid_since.to_string() }] }),
        );
    let auth = manager().await.auth()?;
    let token = id_token(token, "kid-1");

    assert!(auth.verify_id_token(&token, false, 0).await.is_ok());
    let error = auth.verify_id_token(&token, true, 0).await.unwrap_err();
    assert_eq!(firebase_error(&error), &FirebaseError::RevokedIdToken);
    Ok(())
}

#[laravel::test(app = create)]
async fn tenant_tokens_must_belong_to_the_tenant(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("www.googleapis.com/robot/*", |_: &Request| keys_endpoint());
    let auth = manager().await.project(Some("tenant"))?.auth()?;

    let token = id_token(claims(json!({ "firebase": { "tenant": "tenant-1" } })), "kid-1");
    assert!(auth.verify_id_token(&token, false, 0).await.is_ok());

    let token = id_token(claims(json!({ "firebase": { "tenant": "tenant-2" } })), "kid-1");
    assert!(auth.verify_id_token(&token, false, 0).await.is_err());
    Ok(())
}

#[laravel::test(app = create)]
async fn custom_tokens_are_signed_by_the_service_account(_app: Application) -> laravel::Result<()> {
    let auth = manager().await.project(Some("tenant"))?.auth()?;
    let mut extra = Map::new();
    extra.insert("premium".into(), true.into());

    let token = auth.create_custom_token("uid-1", extra)?;

    let mut validation = Validation::new(Algorithm::RS256);
    validation
        .set_audience(&["https://identitytoolkit.googleapis.com/google.identity.identitytoolkit.v1.IdentityToolkit"]);
    let claims = jsonwebtoken::decode::<Map<String, Value>>(
        &token,
        &DecodingKey::from_rsa_pem(CERT.as_bytes()).unwrap(),
        &validation,
    )
    .unwrap()
    .claims;
    assert_eq!(claims["uid"], "uid-1");
    assert_eq!(claims["iss"], "client@project.iam.gserviceaccount.com");
    assert_eq!(claims["sub"], "client@project.iam.gserviceaccount.com");
    assert_eq!(claims["claims"], json!({ "premium": true }));
    assert_eq!(claims["tenant_id"], "tenant-1");
    assert_eq!(claims["exp"].as_u64().unwrap() - claims["iat"].as_u64().unwrap(), 3600);

    assert!(auth.create_custom_token("", Map::new()).is_err());
    assert!(auth.create_custom_token_with_ttl("uid", Map::new(), 3601).is_err());
    Ok(())
}

const ACCOUNTS: &str = "https://identitytoolkit.googleapis.com/v1/projects/project/accounts";

fn user_json() -> Value {
    json!({ "users": [{
        "localId": "uid-1",
        "email": "taylor@example.com",
        "emailVerified": true,
        "displayName": "Taylor",
        "disabled": false,
        "createdAt": "1700000000000",
        "lastLoginAt": "1700000100000",
        "validSince": "1700000000",
        "customAttributes": "{\"admin\":true}",
        "providerUserInfo": [{ "providerId": "password" }],
    }] })
}

#[laravel::test(app = create)]
async fn users_are_created_read_updated_and_deleted(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "oauth2.googleapis.com/token",
            json!({ "access_token": "t", "expires_in": 3600 }),
        )
        .with("*/accounts:lookup", user_json())
        .with("*/accounts:update", json!({ "localId": "uid-1" }))
        .with("*/accounts:delete", json!({}))
        .with("*/accounts", json!({ "localId": "uid-1" }));
    let auth = manager().await.auth()?;

    let user = auth
        .create_user(
            UserProperties::new()
                .email("taylor@example.com")
                .password("secret123")
                .disabled(false),
        )
        .await?;
    assert_eq!(user.uid, "uid-1");
    assert_eq!(user.email.as_deref(), Some("taylor@example.com"));
    assert!(user.email_verified);
    assert_eq!(user.metadata.created_at, Some(1_700_000_000));
    assert_eq!(user.tokens_valid_after_time, Some(1_700_000_000));
    assert_eq!(user.custom_claims["admin"], true);
    http.assert_sent(|request| {
        request.url() == ACCOUNTS
            && request.has_header("authorization", "Bearer t")
            && request.data() == json!({ "email": "taylor@example.com", "password": "secret123", "disabled": false })
    });

    auth.update_user("uid-1", UserProperties::new().display_name("Taylor O.").disabled(true))
        .await?;
    http.assert_sent(|request| {
        request.url() == format!("{ACCOUNTS}:update")
            && request.data() == json!({ "displayName": "Taylor O.", "disableUser": true, "localId": "uid-1" })
    });

    auth.get_user_by_email("taylor@example.com").await?;
    http.assert_sent(|request| request.data() == json!({ "email": ["taylor@example.com"] }));

    let mut claims = Map::new();
    claims.insert("admin".into(), true.into());
    auth.set_custom_user_claims("uid-1", claims).await?;
    http.assert_sent(|request| request.data()["customAttributes"] == "{\"admin\":true}");

    auth.delete_user("uid-1").await?;
    http.assert_sent(|request| {
        request.url() == format!("{ACCOUNTS}:delete") && request.data() == json!({ "localId": "uid-1" })
    });
    Ok(())
}

#[laravel::test(app = create)]
async fn auth_errors_are_mapped(_app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "oauth2.googleapis.com/token",
            json!({ "access_token": "t", "expires_in": 3600 }),
        )
        .with(
            "*/accounts:lookup",
            json!({ "kind": "identitytoolkit#GetAccountInfoResponse" }),
        )
        .with(
            "*/accounts",
            client::response()
                .status(400)
                .json(json!({ "error": { "code": 400, "message": "EMAIL_EXISTS" } })),
        );
    let auth = manager().await.auth()?;

    let error = auth.get_user("missing").await.unwrap_err();
    assert!(matches!(firebase_error(&error), FirebaseError::UserNotFound(_)));

    let error = auth
        .create_user(UserProperties::new().email("taken@example.com"))
        .await
        .unwrap_err();
    assert_eq!(
        firebase_error(&error),
        &FirebaseError::EmailExists("EMAIL_EXISTS".into())
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn tenant_requests_go_to_the_tenant(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "oauth2.googleapis.com/token",
            json!({ "access_token": "t", "expires_in": 3600 }),
        )
        .with("*/accounts:lookup", user_json());

    manager()
        .await
        .project(Some("tenant"))?
        .auth()?
        .get_user("uid-1")
        .await?;

    http.assert_sent(|request| {
        request.url() == "https://identitytoolkit.googleapis.com/v1/projects/project/tenants/tenant-1/accounts:lookup"
    });
    Ok(())
}
