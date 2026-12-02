//! Cloud Messaging: firebase-php's `Messaging`, on the FCM HTTP v1 API.

use std::collections::BTreeMap;
use std::sync::Arc;

use futures_util::future::join_all;
use laravel::http::client::{self, Response};
use serde_json::{Map, Value, json};

use crate::credentials::GoogleClient;
use crate::error::FirebaseError;

const FCM_URL: &str = "https://fcm.googleapis.com/v1/projects";
const IID_URL: &str = "https://iid.googleapis.com/iid/v1";

/// The most messages `send_multicast` and `send_all` send at once: `MAX_MESSAGES`.
const MAX_MESSAGES: usize = 500;
/// The most registration tokens a topic request takes: `MAX_REGISTRATION_TOKENS`.
const MAX_TOPIC_TOKENS: usize = 1000;

/// Who a message goes to: `MessageTarget`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageTarget {
    /// A device's registration token.
    Token(String),
    /// The devices subscribed to a topic.
    Topic(String),
    /// The devices whose topics match a condition, such as `'a' in topics && 'b' in topics`.
    Condition(String),
}

impl MessageTarget {
    /// The target's kind, as FCM names the field: `token`, `topic` or `condition`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Token(_) => "token",
            Self::Topic(_) => "topic",
            Self::Condition(_) => "condition",
        }
    }

    /// The token, topic or condition.
    pub fn value(&self) -> &str {
        match self {
            Self::Token(value) | Self::Topic(value) | Self::Condition(value) => value,
        }
    }
}

/// A notification's title, body and image: `Notification`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notification {
    /// The title.
    pub title: Option<String>,
    /// The body.
    pub body: Option<String>,
    /// The image's URL.
    pub image_url: Option<String>,
}

impl Notification {
    /// A notification with a title and body: `Notification::create()`.
    pub fn create(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: Some(title.into()),
            body: Some(body.into()),
            image_url: None,
        }
    }

    /// Sets the image: `withImageUrl()`.
    #[must_use]
    pub fn with_image_url(mut self, url: impl Into<String>) -> Self {
        self.image_url = Some(url.into());
        self
    }

    fn to_json(&self) -> Value {
        let mut json = Map::new();
        for (key, value) in [("title", &self.title), ("body", &self.body), ("image", &self.image_url)] {
            if let Some(value) = value {
                json.insert(key.into(), value.clone().into());
            }
        }
        Value::Object(json)
    }
}

/// A message to send: firebase-php's `CloudMessage`.
///
/// ```ignore
/// use laravel_firebase::{CloudMessage, Notification};
///
/// let message = CloudMessage::new()
///     .to_token("device-token")?
///     .with_notification(Notification::create("Invoice paid", "Thanks!"))
///     .with_data([("invoice_id", "42")])
///     .with_android_config(serde_json::json!({ "priority": "high" }));
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CloudMessage {
    target: Option<MessageTarget>,
    notification: Option<Notification>,
    data: BTreeMap<String, String>,
    android: Option<Value>,
    apns: Option<Value>,
    webpush: Option<Value>,
    fcm_options: Option<Value>,
}

impl CloudMessage {
    /// An empty message: `CloudMessage::new()`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sends the message to a target: `withTarget()`.
    ///
    /// # Errors
    ///
    /// Fails when the token is empty, the topic name is invalid, or the condition is empty.
    pub fn with_target(mut self, target: MessageTarget) -> Result<Self, FirebaseError> {
        self.target = Some(match target {
            MessageTarget::Token(token) if token.trim().is_empty() => {
                return Err(FirebaseError::InvalidArgument("The registration token is empty".into()));
            }
            MessageTarget::Topic(topic) => MessageTarget::Topic(topic_name(&topic)?),
            MessageTarget::Condition(condition) => {
                let condition = condition.trim().replace('"', "'");
                if condition.is_empty() {
                    return Err(FirebaseError::InvalidArgument("The condition is empty".into()));
                }
                MessageTarget::Condition(condition)
            }
            target => target,
        });
        Ok(self)
    }

    /// Sends the message to a device: `toToken()`.
    ///
    /// # Errors
    ///
    /// Fails when the token is empty.
    pub fn to_token(self, token: impl Into<String>) -> Result<Self, FirebaseError> {
        self.with_target(MessageTarget::Token(token.into()))
    }

    /// Sends the message to a topic's subscribers: `toTopic()`. A leading `/topics/` is removed.
    ///
    /// # Errors
    ///
    /// Fails when the topic name is invalid.
    pub fn to_topic(self, topic: impl Into<String>) -> Result<Self, FirebaseError> {
        self.with_target(MessageTarget::Topic(topic.into()))
    }

    /// Sends the message to the devices matching a condition: `toCondition()`.
    ///
    /// # Errors
    ///
    /// Fails when the condition is empty.
    pub fn to_condition(self, condition: impl Into<String>) -> Result<Self, FirebaseError> {
        self.with_target(MessageTarget::Condition(condition.into()))
    }

    /// The target, if one is set.
    pub fn target(&self) -> Option<&MessageTarget> {
        self.target.as_ref()
    }

    /// Sets the notification: `withNotification()`.
    #[must_use]
    pub fn with_notification(mut self, notification: Notification) -> Self {
        self.notification = Some(notification);
        self
    }

    /// Sets the data payload: `withData()`. FCM takes strings only.
    #[must_use]
    pub fn with_data<K: Into<String>, V: Into<String>>(mut self, data: impl IntoIterator<Item = (K, V)>) -> Self {
        self.data = data
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect();
        self
    }

    /// Sets the Android options, as FCM's `AndroidConfig` object: `withAndroidConfig()`.
    #[must_use]
    pub fn with_android_config(mut self, config: Value) -> Self {
        self.android = Some(config);
        self
    }

    /// Sets the APNs options, as FCM's `ApnsConfig` object: `withApnsConfig()`.
    #[must_use]
    pub fn with_apns_config(mut self, config: Value) -> Self {
        self.apns = Some(config);
        self
    }

    /// Sets the Web Push options, as FCM's `WebpushConfig` object: `withWebPushConfig()`.
    #[must_use]
    pub fn with_web_push_config(mut self, config: Value) -> Self {
        self.webpush = Some(config);
        self
    }

    /// Sets the FCM options, such as `analytics_label`: `withFcmOptions()`.
    #[must_use]
    pub fn with_fcm_options(mut self, options: Value) -> Self {
        self.fcm_options = Some(options);
        self
    }

    /// The message as FCM's `Message` object: `jsonSerialize()`.
    pub fn to_json(&self) -> Value {
        let mut json = Map::new();
        if let Some(target) = &self.target {
            json.insert(target.kind().into(), target.value().into());
        }
        if let Some(notification) = &self.notification {
            json.insert("notification".into(), notification.to_json());
        }
        if !self.data.is_empty() {
            json.insert("data".into(), json!(self.data));
        }
        for (key, value) in [
            ("android", &self.android),
            ("apns", &self.apns),
            ("webpush", &self.webpush),
            ("fcm_options", &self.fcm_options),
        ] {
            if let Some(value) = value {
                json.insert(key.into(), value.clone());
            }
        }
        Value::Object(json)
    }
}

/// A topic name, without a leading `/topics/`: `Topic::fromValue()`.
fn topic_name(topic: &str) -> Result<String, FirebaseError> {
    let name = topic.trim().trim_start_matches("/topics/").trim_matches('"');
    let valid = |c: char| c.is_ascii_alphanumeric() || "-_.~%".contains(c);
    if name.is_empty() || !name.chars().all(valid) {
        return Err(FirebaseError::InvalidArgument(format!(
            "Invalid topic name \"{name}\": it must match /^[a-zA-Z0-9-_.~%]+$/"
        )));
    }
    Ok(name.to_owned())
}

/// The outcome of one message: `SendReport`.
#[derive(Debug, Clone)]
pub struct SendReport {
    target: MessageTarget,
    result: Option<Value>,
    error: Option<FirebaseError>,
}

impl SendReport {
    /// Who the message went to.
    pub fn target(&self) -> &MessageTarget {
        &self.target
    }

    /// Whether FCM accepted the message: `isSuccess()`.
    pub fn is_success(&self) -> bool {
        self.error.is_none()
    }

    /// Whether FCM refused the message: `isFailure()`.
    pub fn is_failure(&self) -> bool {
        self.error.is_some()
    }

    /// FCM's answer, such as `{"name": "projects/…/messages/…"}`: `result()`.
    pub fn result(&self) -> Option<&Value> {
        self.result.as_ref()
    }

    /// Why FCM refused the message: `error()`.
    pub fn error(&self) -> Option<&FirebaseError> {
        self.error.as_ref()
    }

    /// Whether the target isn't known, such as an expired token: `messageTargetWasInvalid()`.
    pub fn message_target_was_invalid(&self) -> bool {
        matches!(self.error, Some(FirebaseError::NotFound(_)))
    }

    /// Whether the message was invalid: `messageWasInvalid()`.
    pub fn message_was_invalid(&self) -> bool {
        matches!(self.error, Some(FirebaseError::InvalidMessage(_)))
    }
}

/// The outcomes of several messages: `MulticastSendReport`.
#[derive(Debug, Clone, Default)]
pub struct MulticastSendReport {
    items: Vec<SendReport>,
}

impl MulticastSendReport {
    /// Every outcome, in the order the messages were given.
    pub fn items(&self) -> &[SendReport] {
        &self.items
    }

    /// The accepted messages: `successes()`.
    pub fn successes(&self) -> Vec<&SendReport> {
        self.items.iter().filter(|item| item.is_success()).collect()
    }

    /// The refused messages: `failures()`.
    pub fn failures(&self) -> Vec<&SendReport> {
        self.items.iter().filter(|item| item.is_failure()).collect()
    }

    /// Whether any message was refused: `hasFailures()`.
    pub fn has_failures(&self) -> bool {
        self.items.iter().any(SendReport::is_failure)
    }

    /// How many messages were sent: `count()`.
    pub fn count(&self) -> usize {
        self.items.len()
    }

    fn tokens(&self, filter: impl Fn(&SendReport) -> bool) -> Vec<String> {
        self.items
            .iter()
            .filter(|item| filter(item))
            .filter_map(|item| match &item.target {
                MessageTarget::Token(token) => Some(token.clone()),
                _ => None,
            })
            .collect()
    }

    /// The tokens of the accepted messages: `validTokens()`.
    pub fn valid_tokens(&self) -> Vec<String> {
        self.tokens(SendReport::is_success)
    }

    /// The tokens FCM doesn't know, such as those of uninstalled apps: `unknownTokens()`.
    pub fn unknown_tokens(&self) -> Vec<String> {
        self.tokens(SendReport::message_target_was_invalid)
    }

    /// The tokens FCM refused as invalid: `invalidTokens()`.
    pub fn invalid_tokens(&self) -> Vec<String> {
        self.tokens(SendReport::message_was_invalid)
    }
}

/// The registration tokens by validity: what `validateRegistrationTokens()` returns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegistrationTokenValidation {
    /// Tokens FCM accepts: `valid`.
    pub valid: Vec<String>,
    /// Tokens FCM doesn't know: `unknown`.
    pub unknown: Vec<String>,
    /// Tokens FCM refuses: `invalid`.
    pub invalid: Vec<String>,
}

/// For each topic, each token's outcome: `OK` or the error. What PHP's topic methods return.
pub type TopicManagementResult = BTreeMap<String, BTreeMap<String, String>>;

/// Cloud Messaging: firebase-php's `Messaging`. Resolve it with `Inject<Messaging>` for the
/// default project, or from [`FirebaseProject::messaging`](crate::FirebaseProject::messaging).
#[derive(Debug, Clone)]
pub struct Messaging {
    client: Arc<GoogleClient>,
}

impl Messaging {
    pub(crate) fn new(client: Arc<GoogleClient>) -> Self {
        Self { client }
    }

    fn send_url(&self) -> String {
        format!("{FCM_URL}/{}/messages:send", self.client.service_account.project_id)
    }

    async fn post(&self, url: String, body: Value) -> laravel::Result<Response> {
        let request = self.client.authorized(client::post(url)).await?;
        Ok(request.json(body).await?)
    }

    /// Sends a message, returning FCM's answer: `send()`.
    ///
    /// # Errors
    ///
    /// Fails when the message has no target, or FCM refuses it: [`FirebaseError::NotFound`] for an
    /// unknown token, [`FirebaseError::InvalidMessage`] for an invalid message, and so on.
    pub async fn send(&self, message: &CloudMessage) -> laravel::Result<Value> {
        self.send_message(message, false).await
    }

    /// Asks FCM to validate a message without sending it: `validate()`.
    ///
    /// # Errors
    ///
    /// Fails as [`send`](Self::send) does.
    pub async fn validate(&self, message: &CloudMessage) -> laravel::Result<Value> {
        self.send_message(message, true).await
    }

    async fn send_message(&self, message: &CloudMessage, validate_only: bool) -> laravel::Result<Value> {
        if message.target.is_none() {
            return Err(FirebaseError::InvalidArgument("The message has no target".into()).into());
        }
        let mut body = json!({ "message": message.to_json() });
        if validate_only {
            body["validate_only"] = true.into();
        }
        let response = self.post(self.send_url(), body).await?;
        if response.successful() {
            return Ok(response.json()?);
        }
        Err(messaging_error(&response).into())
    }

    /// Sends a message to each registration token: `sendMulticast()`. The requests are sent
    /// concurrently.
    ///
    /// # Errors
    ///
    /// Fails when more than 500 tokens are given, or a token is empty. Refused messages are in the
    /// report.
    pub async fn send_multicast<T: Into<String>>(
        &self,
        message: &CloudMessage,
        tokens: impl IntoIterator<Item = T>,
        validate_only: bool,
    ) -> laravel::Result<MulticastSendReport> {
        let messages = tokens
            .into_iter()
            .map(|token| message.clone().to_token(token))
            .collect::<Result<Vec<_>, _>>()?;
        self.send_all(messages, validate_only).await
    }

    /// Sends several messages: `sendAll()`. The requests are sent concurrently.
    ///
    /// # Errors
    ///
    /// Fails when more than 500 messages are given, or one has no target. Refused messages are in
    /// the report.
    pub async fn send_all(
        &self,
        messages: impl IntoIterator<Item = CloudMessage>,
        validate_only: bool,
    ) -> laravel::Result<MulticastSendReport> {
        let messages: Vec<CloudMessage> = messages.into_iter().collect();
        if messages.len() > MAX_MESSAGES {
            return Err(
                FirebaseError::InvalidArgument(format!("Only {MAX_MESSAGES} messages can be sent at a time")).into(),
            );
        }
        let results = join_all(messages.iter().map(|message| self.send_message(message, validate_only))).await;
        let items = messages
            .into_iter()
            .zip(results)
            .map(|(message, result)| {
                let target = message.target.clone().ok_or_else(|| {
                    laravel::Error::from(FirebaseError::InvalidArgument("The message has no target".into()))
                })?;
                Ok(match result {
                    Ok(value) => SendReport {
                        target,
                        result: Some(value),
                        error: None,
                    },
                    Err(error) => SendReport {
                        target,
                        result: None,
                        error: Some(error.downcast_ref::<FirebaseError>().cloned().ok_or(error)?),
                    },
                })
            })
            .collect::<laravel::Result<Vec<_>>>()?;
        Ok(MulticastSendReport { items })
    }

    /// Sorts registration tokens into valid, unknown and invalid ones, by asking FCM to validate
    /// a message to each: `validateRegistrationTokens()`.
    ///
    /// # Errors
    ///
    /// Fails as [`send_multicast`](Self::send_multicast) does.
    pub async fn validate_registration_tokens<T: Into<String>>(
        &self,
        tokens: impl IntoIterator<Item = T>,
    ) -> laravel::Result<RegistrationTokenValidation> {
        let report = self.send_multicast(&CloudMessage::new(), tokens, true).await?;
        Ok(RegistrationTokenValidation {
            valid: report.valid_tokens(),
            unknown: report.unknown_tokens(),
            invalid: report.invalid_tokens(),
        })
    }

    /// Subscribes registration tokens to a topic: `subscribeToTopic()`.
    ///
    /// # Errors
    ///
    /// Fails when the topic name is invalid, more than 1,000 tokens are given, or the request
    /// fails.
    pub async fn subscribe_to_topic<T: Into<String>>(
        &self,
        topic: &str,
        tokens: impl IntoIterator<Item = T>,
    ) -> laravel::Result<TopicManagementResult> {
        self.subscribe_to_topics([topic], tokens).await
    }

    /// Subscribes registration tokens to several topics: `subscribeToTopics()`.
    ///
    /// # Errors
    ///
    /// Fails as [`subscribe_to_topic`](Self::subscribe_to_topic) does.
    pub async fn subscribe_to_topics<T: Into<String>>(
        &self,
        topics: impl IntoIterator<Item = &str>,
        tokens: impl IntoIterator<Item = T>,
    ) -> laravel::Result<TopicManagementResult> {
        self.manage_topics("batchAdd", topics, tokens).await
    }

    /// Unsubscribes registration tokens from a topic: `unsubscribeFromTopic()`.
    ///
    /// # Errors
    ///
    /// Fails as [`subscribe_to_topic`](Self::subscribe_to_topic) does.
    pub async fn unsubscribe_from_topic<T: Into<String>>(
        &self,
        topic: &str,
        tokens: impl IntoIterator<Item = T>,
    ) -> laravel::Result<TopicManagementResult> {
        self.unsubscribe_from_topics([topic], tokens).await
    }

    /// Unsubscribes registration tokens from several topics: `unsubscribeFromTopics()`.
    ///
    /// # Errors
    ///
    /// Fails as [`subscribe_to_topic`](Self::subscribe_to_topic) does.
    pub async fn unsubscribe_from_topics<T: Into<String>>(
        &self,
        topics: impl IntoIterator<Item = &str>,
        tokens: impl IntoIterator<Item = T>,
    ) -> laravel::Result<TopicManagementResult> {
        self.manage_topics("batchRemove", topics, tokens).await
    }

    async fn manage_topics<T: Into<String>>(
        &self,
        operation: &str,
        topics: impl IntoIterator<Item = &str>,
        tokens: impl IntoIterator<Item = T>,
    ) -> laravel::Result<TopicManagementResult> {
        let tokens: Vec<String> = tokens.into_iter().map(Into::into).collect();
        if tokens.is_empty() || tokens.len() > MAX_TOPIC_TOKENS {
            return Err(FirebaseError::InvalidArgument(format!(
                "Between 1 and {MAX_TOPIC_TOKENS} registration tokens are needed"
            ))
            .into());
        }
        let topics = topics.into_iter().map(topic_name).collect::<Result<Vec<_>, _>>()?;
        let url = format!("{IID_URL}:{operation}");

        let mut outcome = TopicManagementResult::new();
        for topic in topics {
            let request = self.client.authorized(client::post(&url)).await?;
            let response = request
                .header("access_token_auth", "true")
                .json(json!({ "to": format!("/topics/{topic}"), "registration_tokens": tokens }))
                .await?;
            if !response.successful() {
                return Err(messaging_error(&response).into());
            }
            let body: Value = response.json()?;
            let results = body["results"].as_array().cloned().unwrap_or_default();
            let per_token = tokens
                .iter()
                .enumerate()
                .map(|(index, token)| {
                    let error = results.get(index).and_then(|result| result["error"].as_str());
                    (token.clone(), error.unwrap_or("OK").to_owned())
                })
                .collect();
            outcome.insert(topic, per_token);
        }
        Ok(outcome)
    }
}

/// The error of a refused FCM request, by status: `MessagingApiExceptionConverter`.
fn messaging_error(response: &Response) -> FirebaseError {
    let body: Value = serde_json::from_str(&response.text()).unwrap_or(Value::Null);
    let message = body["error"]["message"]
        .as_str()
        .or_else(|| body["error"].as_str())
        .map_or_else(|| response.text().into_owned(), str::to_owned);
    match response.status().as_u16() {
        400 => FirebaseError::InvalidMessage(message),
        401 | 403 => FirebaseError::AuthenticationError(message),
        404 => FirebaseError::NotFound(message),
        429 => FirebaseError::QuotaExceeded(message),
        500 => FirebaseError::ServerError(message),
        503 => FirebaseError::ServerUnavailable(message),
        _ => FirebaseError::MessagingError(message),
    }
}
