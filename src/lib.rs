//! SigmaOS-waydroid — Android container session management.
//!
//! Plans and validates Android container sessions: image selection,
//! bind-mount layout, property overrides, and shared-folder mapping.
//! The crate produces declarative session specs; the runtime component
//! applies them.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Errors from session management.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum WaydroidError {
    #[error("invalid session name '{0}' (use lowercase letters, digits, '-', '_')")]
    BadName(String),
    #[error("image not found: {0}")]
    ImageNotFound(String),
    #[error("path escapes allowed roots: {0}")]
    PathEscape(PathBuf),
    #[error("duplicate bind mount target: {0}")]
    DuplicateMount(PathBuf),
    #[error("invalid property '{0}': {1}")]
    BadProperty(String, String),
    #[error("session already exists: {0}")]
    Exists(String),
    #[error("session not found: {0}")]
    NotFound(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// CPU/RAM allocation for a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resources {
    pub cpus: u32,
    pub memory_mb: u64,
    pub swap_mb: u64,
    pub gfx_mode: GfxMode,
}

/// Graphics translation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GfxMode {
    /// Software rendering (slow, always works).
    Sw,
    /// Hardware-accelerated via host GPU passthrough.
    Hw,
    /// Auto-detect at session start.
    Auto,
}

impl Default for Resources {
    fn default() -> Self {
        Self {
            cpus: 2,
            memory_mb: 2048,
            swap_mb: 512,
            gfx_mode: GfxMode::Auto,
        }
    }
}

/// One bind mount: host path → guest path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BindMount {
    pub host: PathBuf,
    pub guest: PathBuf,
    /// Mount read-only inside the container.
    pub read_only: bool,
}

/// Android system property override.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Property {
    pub key: String,
    pub value: String,
}

/// A complete session specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionSpec {
    pub name: String,
    pub image: String,
    pub resources: Resources,
    pub mounts: Vec<BindMount>,
    pub properties: Vec<Property>,
    /// Android SDK/API level hint for image selection.
    pub android_version: Option<String>,
}

/// Validate a session name: `[a-z0-9][a-z0-9_-]{0,31}`.
pub fn valid_session_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
}

/// Session manager holding registered images and sessions.
#[derive(Debug, Default)]
pub struct SessionManager {
    images: Vec<String>,
    sessions: BTreeMap<String, SessionSpec>,
    /// Roots a bind-mount host path must live under (defense against
    /// mounting arbitrary host paths into the guest).
    allowed_mount_roots: Vec<PathBuf>,
}

impl SessionManager {
    pub fn new() -> Self {
        Self {
            images: Vec::new(),
            sessions: BTreeMap::new(),
            allowed_mount_roots: vec![
                PathBuf::from("/home"),
                PathBuf::from("/media"),
                PathBuf::from("/mnt"),
                PathBuf::from("/run/media"),
            ],
        }
    }

    /// Restrict bind-mount roots further (e.g. single-user setups).
    pub fn with_mount_roots(mut self, roots: Vec<PathBuf>) -> Self {
        self.allowed_mount_roots = roots;
        self
    }

    /// Register an available container image.
    pub fn add_image(&mut self, image: impl Into<String>) {
        self.images.push(image.into());
    }

    pub fn images(&self) -> &[String] {
        &self.images
    }

    /// Build and register a session, validating everything up front
    /// (fail-fast: nothing partial is stored).
    pub fn create(&mut self, spec: SessionSpec) -> Result<(), WaydroidError> {
        if !valid_session_name(&spec.name) {
            return Err(WaydroidError::BadName(spec.name));
        }
        if self.sessions.contains_key(&spec.name) {
            return Err(WaydroidError::Exists(spec.name));
        }
        if !self.images.iter().any(|i| i == &spec.image) {
            return Err(WaydroidError::ImageNotFound(spec.image));
        }
        self.validate_mounts(&spec)?;
        self.validate_properties(&spec)?;
        self.sessions.insert(spec.name.clone(), spec);
        Ok(())
    }

    fn validate_mounts(&self, spec: &SessionSpec) -> Result<(), WaydroidError> {
        let mut targets = std::collections::BTreeSet::new();
        for m in &spec.mounts {
            if !targets.insert(m.guest.clone()) {
                return Err(WaydroidError::DuplicateMount(m.guest.clone()));
            }
            // Host path must exist-or-be-creatable under an allowed root.
            let allowed = self
                .allowed_mount_roots
                .iter()
                .any(|root| m.host.starts_with(root) || root.starts_with(&m.host));
            if !allowed {
                return Err(WaydroidError::PathEscape(m.host.clone()));
            }
            if m.guest.as_os_str().is_empty() || !m.guest.is_absolute() {
                return Err(WaydroidError::PathEscape(m.guest.clone()));
            }
        }
        Ok(())
    }

    fn validate_properties(&self, spec: &SessionSpec) -> Result<(), WaydroidError> {
        for p in &spec.properties {
            // Android property keys: dot-separated segments, [a-zA-Z0-9_.]
            let ok_key = !p.key.is_empty()
                && p.key.len() <= 92
                && p.key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
                && !p.key.starts_with('.')
                && !p.key.ends_with('.');
            if !ok_key {
                return Err(WaydroidError::BadProperty(p.key.clone(), "bad key".into()));
            }
            if p.value.len() > 92 || p.value.contains('\n') || p.value.contains('\0') {
                return Err(WaydroidError::BadProperty(
                    p.key.clone(),
                    "bad value".into(),
                ));
            }
        }
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&SessionSpec> {
        self.sessions.get(name)
    }

    pub fn remove(&mut self, name: &str) -> Result<SessionSpec, WaydroidError> {
        self.sessions
            .remove(name)
            .ok_or_else(|| WaydroidError::NotFound(name.to_string()))
    }

    pub fn list(&self) -> Vec<&SessionSpec> {
        self.sessions.values().collect()
    }

    /// Materialize the `waydroid prop set` argument list for a session.
    pub fn property_args(&self, name: &str) -> Result<Vec<(String, String)>, WaydroidError> {
        Ok(self
            .get(name)
            .ok_or_else(|| WaydroidError::NotFound(name.to_string()))?
            .properties
            .iter()
            .map(|p| (p.key.clone(), p.value.clone()))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager() -> SessionManager {
        let mut m = SessionManager::new();
        m.add_image("lineage/waydroid_x86_64:14");
        m
    }

    fn spec(name: &str) -> SessionSpec {
        SessionSpec {
            name: name.to_string(),
            image: "lineage/waydroid_x86_64:14".to_string(),
            resources: Resources::default(),
            mounts: vec![],
            properties: vec![],
            android_version: Some("14".into()),
        }
    }

    #[test]
    fn session_name_validation() {
        // Arrange & Act & Assert
        assert!(valid_session_name("pixel-8"));
        assert!(valid_session_name("tab_2"));
        assert!(!valid_session_name(""));
        assert!(!valid_session_name("-lead"));
        assert!(!valid_session_name("has space"));
        assert!(!valid_session_name("Upper"));
        assert!(!valid_session_name(&"a".repeat(33)));
    }

    #[test]
    fn create_and_get_session() {
        // Arrange
        let mut m = manager();
        // Act
        m.create(spec("main")).unwrap();
        // Assert
        assert_eq!(m.get("main").unwrap().image, "lineage/waydroid_x86_64:14");
        assert_eq!(m.list().len(), 1);
    }

    #[test]
    fn create_rejects_duplicate_and_bad_name() {
        // Arrange
        let mut m = manager();
        m.create(spec("main")).unwrap();
        // Act & Assert
        assert!(matches!(
            m.create(spec("main")),
            Err(WaydroidError::Exists(_))
        ));
        assert!(matches!(
            m.create(spec("BAD NAME")),
            Err(WaydroidError::BadName(_))
        ));
    }

    #[test]
    fn create_requires_registered_image() {
        // Arrange
        let mut m = manager();
        let mut s = spec("x");
        s.image = "unknown:image".into();
        // Act & Assert
        assert!(matches!(m.create(s), Err(WaydroidError::ImageNotFound(_))));
    }

    #[test]
    fn bind_mounts_must_be_under_allowed_roots() {
        // Arrange
        let mut m = manager();
        let mut s = spec("mnt");
        s.mounts.push(BindMount {
            host: PathBuf::from("/etc/shadow"),
            guest: PathBuf::from("/mnt/data/etc"),
            read_only: true,
        });
        // Act & Assert
        assert!(matches!(m.create(s), Err(WaydroidError::PathEscape(_))));
    }

    #[test]
    fn bind_mounts_accept_home_and_media() {
        // Arrange
        let mut m = manager();
        let mut s = spec("ok");
        s.mounts.push(BindMount {
            host: PathBuf::from("/home/user/Download"),
            guest: PathBuf::from("/mnt/data/Download"),
            read_only: false,
        });
        // Act & Assert
        assert!(m.create(s).is_ok());
    }

    #[test]
    fn duplicate_guest_mount_rejected() {
        // Arrange
        let mut m = manager();
        let mut s = spec("dup");
        for _ in 0..2 {
            s.mounts.push(BindMount {
                host: PathBuf::from("/home/user/a"),
                guest: PathBuf::from("/mnt/data/x"),
                read_only: true,
            });
        }
        // Act & Assert
        assert!(matches!(m.create(s), Err(WaydroidError::DuplicateMount(_))));
    }

    #[test]
    fn property_validation() {
        // Arrange
        let mut m = manager();
        let mut s = spec("props");
        s.properties.push(Property {
            key: "persist.waydroid.no_network".into(),
            value: "0".into(),
        });
        s.properties.push(Property {
            key: "bad key!".into(),
            value: "x".into(),
        });
        // Act & Assert
        assert!(matches!(m.create(s), Err(WaydroidError::BadProperty(_, _))));
    }

    #[test]
    fn property_args_roundtrip() {
        // Arrange
        let mut m = manager();
        let mut s = spec("p2");
        s.properties.push(Property {
            key: "ro.debuggable".into(),
            value: "1".into(),
        });
        m.create(s).unwrap();
        // Act
        let args = m.property_args("p2").unwrap();
        // Assert
        assert_eq!(args, vec![("ro.debuggable".to_string(), "1".to_string())]);
    }

    #[test]
    fn remove_returns_spec_or_not_found() {
        // Arrange
        let mut m = manager();
        m.create(spec("tmp")).unwrap();
        // Act & Assert
        assert!(m.remove("tmp").is_ok());
        assert!(matches!(m.remove("tmp"), Err(WaydroidError::NotFound(_))));
    }
}
