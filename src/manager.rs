//! The project manager and its projects: `FirebaseProjectManager` and `FirebaseProject`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use crate::auth::Auth;
use crate::config::{FirebaseConfig, ProjectConfig};
use crate::credentials::{GoogleClient, ServiceAccount};
use crate::error::FirebaseError;
use crate::messaging::Messaging;

/// The configured Firebase projects: `FirebaseProjectManager`, behind the `Firebase` facade
/// ([`firebase()`](crate::firebase)). Resolve it with `Inject<FirebaseProjectManager>`.
#[derive(Debug)]
pub struct FirebaseProjectManager {
    config: FirebaseConfig,
    base_path: PathBuf,
    default: Mutex<String>,
    projects: Mutex<HashMap<String, FirebaseProject>>,
}

impl FirebaseProjectManager {
    /// A manager for the configured projects. Relative credentials paths resolve against
    /// `base_path`.
    pub fn new(config: FirebaseConfig, base_path: impl Into<PathBuf>) -> Self {
        Self {
            default: Mutex::new(config.default.clone()),
            config,
            base_path: base_path.into(),
            projects: Mutex::new(HashMap::new()),
        }
    }

    /// The project with the name, or the default project for `None`: `project()`. Each project
    /// is configured once and then shared.
    ///
    /// # Errors
    ///
    /// Fails when the project isn't configured, or its credentials can't be read.
    pub fn project(&self, name: Option<&str>) -> Result<FirebaseProject, FirebaseError> {
        let name = name.map_or_else(|| self.default_project(), str::to_owned);
        let mut projects = self.projects.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(project) = projects.get(&name) {
            return Ok(project.clone());
        }
        let config = self
            .config
            .projects
            .get(&name)
            .ok_or_else(|| FirebaseError::InvalidArgument(format!("Firebase project [{name}] not configured.")))?;
        let project = FirebaseProject::configure(&name, config.clone(), &self.base_path)?;
        projects.insert(name, project.clone());
        Ok(project)
    }

    /// The default project's name: `getDefaultProject()`.
    pub fn default_project(&self) -> String {
        self.default.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Changes the default project: `setDefaultProject()`.
    pub fn set_default_project(&self, name: impl Into<String>) {
        *self.default.lock().unwrap_or_else(PoisonError::into_inner) = name.into();
    }

    /// The default project's Auth component, as PHP passes calls to the default project.
    ///
    /// # Errors
    ///
    /// Fails as [`project`](Self::project) and [`FirebaseProject::auth`] do.
    pub fn auth(&self) -> Result<Auth, FirebaseError> {
        self.project(None)?.auth()
    }

    /// The default project's Cloud Messaging component.
    ///
    /// # Errors
    ///
    /// Fails as [`project`](Self::project) and [`FirebaseProject::messaging`] do.
    pub fn messaging(&self) -> Result<Messaging, FirebaseError> {
        self.project(None)?.messaging()
    }
}

/// One configured Firebase project and its components: `FirebaseProject`. Cloning shares it.
#[derive(Debug, Clone)]
pub struct FirebaseProject {
    name: String,
    client: Option<Arc<GoogleClient>>,
}

impl FirebaseProject {
    fn configure(name: &str, config: ProjectConfig, base_path: &std::path::Path) -> Result<Self, FirebaseError> {
        let client = match &config.credentials {
            Some(credentials) => {
                let service_account = ServiceAccount::from_credentials(credentials, base_path)?;
                Some(GoogleClient::new(service_account, config))
            }
            None => None,
        };
        Ok(Self {
            name: name.to_owned(),
            client,
        })
    }

    /// The project's name in the configuration.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The Firebase project ID, from the service account.
    pub fn project_id(&self) -> Option<&str> {
        self.client
            .as_ref()
            .map(|client| client.service_account.project_id.as_str())
    }

    fn client(&self) -> Result<Arc<GoogleClient>, FirebaseError> {
        self.client.clone().ok_or_else(|| {
            FirebaseError::InvalidArgument(format!(
                "Unable to determine the credentials of the Firebase project [{}]: set FIREBASE_CREDENTIALS",
                self.name
            ))
        })
    }

    /// The Auth component: `auth()`.
    ///
    /// # Errors
    ///
    /// Fails when the project has no credentials.
    pub fn auth(&self) -> Result<Auth, FirebaseError> {
        Ok(Auth::new(self.client()?))
    }

    /// The Cloud Messaging component: `messaging()`.
    ///
    /// # Errors
    ///
    /// Fails when the project has no credentials.
    pub fn messaging(&self) -> Result<Messaging, FirebaseError> {
        Ok(Messaging::new(self.client()?))
    }
}
