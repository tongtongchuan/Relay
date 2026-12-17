use super::*;
use serde_json::json;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("relay-test-{}", Uuid::new_v4())))
    }

    fn open(&self) -> Profile {
        Profile::open(self.0.clone()).unwrap()
    }

    fn keys(&self) -> Vec<PathBuf> {
        fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|s| s == "key"))
            .collect()
    }

    fn token(&self, id: Uuid) -> String {
        let mut token = Vec::new();
        write_token(&self.0, id, &mut token).unwrap();
        String::from_utf8(token).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn provider() -> ProviderInput {
    ProviderInput {
        id: None,
        name: " Example ".into(),
        base_url: "HTTPS://Example.org/v1/".into(),
        key: Some("synthetic-secret".into()),
        models: vec!["  model-a  ".into(), "model-b".into(), "model-a".into()],
    }
}

#[test]
fn settings_and_credentials_have_separate_lifetimes() {
    let f = Fixture::new();
    let first = f.open().save_provider(provider()).unwrap();
    let public = json!(f.open().settings());
    assert_eq!(
        public,
        json!({"workspaces":[],"providers":[{
            "id":first.id, "name":"Example","models":["model-a","model-b"],"baseUrl":"https://example.org/v1"
        }]})
    );
    let stored = fs::read_to_string(f.0.join("settings.json")).unwrap();
    assert!(!stored.contains("synthetic-secret"));
    assert_eq!(f.token(first.id), "synthetic-secret");
    let saved = f.keys();
    let edit = || ProviderInput {
        id: Some(first.id),
        key: None,
        name: "Renamed".into(),
        base_url: "https://example.org/v1".into(),
        ..provider()
    };
    let renamed = f.open().save_provider(edit()).unwrap();
    assert_eq!(renamed.id, first.id);
    assert_eq!(f.keys(), saved);

    let rotated = f
        .open()
        .save_provider(ProviderInput {
            key: Some("rotation".into()),
            ..edit()
        })
        .unwrap();
    assert_eq!(rotated.id, first.id);
    assert!(!saved[0].exists());
    assert_eq!(f.token(first.id), "rotation");
    let changed = || ProviderInput {
        base_url: "https://other.example/v1".into(),
        ..edit()
    };
    assert_eq!(
        f.open().save_provider(changed()).err(),
        Some(Problem::InvalidKey)
    );
    assert_eq!(f.token(first.id), "rotation");
    let replaced = f
        .open()
        .save_provider(ProviderInput {
            key: Some("new-key".into()),
            ..changed()
        })
        .unwrap();
    assert_ne!(replaced.id, first.id);
    assert_eq!(
        write_token(&f.0, first.id, io::sink()),
        Err(Problem::MissingProvider)
    );
    assert_eq!(f.token(replaced.id), "new-key");
    f.open().remove_provider(replaced.id).unwrap();
    assert!(f.open().settings().providers.is_empty());
    assert!(f.keys().is_empty());
}

#[test]
fn invalid_input_does_not_leave_partial_settings() {
    let f = Fixture::new();
    for url in [
        "https:///host",
        "file:///tmp",
        "http://a:b@host/v1",
        "https://host?query",
        "https://host#fragment",
        "https://host/a b",
        "host",
    ] {
        assert_eq!(
            f.open()
                .save_provider(ProviderInput {
                    base_url: url.into(),
                    ..provider()
                })
                .err(),
            Some(Problem::InvalidUrl)
        );
    }
    for (input, reason) in [
        (
            ProviderInput {
                name: "  ".into(),
                ..provider()
            },
            Problem::InvalidName,
        ),
        (
            ProviderInput {
                models: vec![],
                ..provider()
            },
            Problem::InvalidModel,
        ),
        (
            ProviderInput {
                models: vec!["a b".into()],
                ..provider()
            },
            Problem::InvalidModel,
        ),
        (
            ProviderInput {
                key: None,
                ..provider()
            },
            Problem::InvalidKey,
        ),
        (
            ProviderInput {
                key: Some("a\nb".into()),
                ..provider()
            },
            Problem::InvalidKey,
        ),
        (
            ProviderInput {
                id: Some(Uuid::new_v4()),
                ..provider()
            },
            Problem::MissingProvider,
        ),
    ] {
        assert_eq!(f.open().save_provider(input).err(), Some(reason));
    }
    assert!(f.keys().is_empty());
    assert!(!f.0.join("settings.json").exists());
}

#[test]
fn failed_manifest_replacement_rolls_back_the_new_key() {
    let f = Fixture::new();
    let first = f.open().save_provider(provider()).unwrap();
    let original = f.keys();
    let profile = f.open();
    // A directory at the destination makes the atomic rename fail on all platforms.
    let settings = f.0.join("settings.json");
    let backup = f.0.join("previous");
    fs::rename(&settings, &backup).unwrap();
    fs::create_dir(&settings).unwrap();
    let edit = ProviderInput {
        id: Some(first.id),
        key: Some("replacement".into()),
        ..provider()
    };
    assert_eq!(profile.save_provider(edit).err(), Some(Problem::Storage));
    assert_eq!(f.keys(), original);
    fs::remove_dir(&settings).unwrap();
    fs::rename(backup, settings).unwrap();
    assert_eq!(f.token(first.id), "synthetic-secret");
}

#[test]
fn workspaces_are_canonical_and_checked_again_before_sending() {
    let f = Fixture::new();
    let p = f.open().save_provider(provider()).unwrap();
    let cwd = f.0.join("中文 folder");
    fs::create_dir(&cwd).unwrap();
    let w = f.open().add_workspace(&cwd).unwrap();
    assert_eq!(f.open().add_workspace(&cwd.join(".")).unwrap().id, w.id);
    assert_eq!(f.open().settings().workspaces.len(), 1);
    assert_eq!(
        f.open().add_workspace(&f.0.join("settings.json")).err(),
        Some(Problem::MissingWorkspace)
    );
    let target = |model: &str| f.open().target(w.id, p.id, model.into());
    assert_eq!(target("other").err(), Some(Problem::InvalidModel));
    assert_eq!(target("model-b").unwrap().cwd, w.path);
    fs::remove_dir(&cwd).unwrap();
    assert_eq!(target("model-b").err(), Some(Problem::MissingWorkspace));
}

#[cfg(unix)]
#[test]
fn user_private_permissions_are_required_for_reads_and_writes() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let p = f.open().save_provider(provider()).unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&f.0), 0o700);
    for file in fs::read_dir(&f.0).unwrap() {
        assert_eq!(mode(&file.unwrap().path()), 0o600);
    }
    fs::set_permissions(&f.keys()[0], fs::Permissions::from_mode(0o644)).unwrap();
    let mut buf = vec![];
    assert_eq!(write_token(&f.0, p.id, &mut buf), Err(Problem::Storage));
    assert!(buf.is_empty());
    fs::set_permissions(&f.0, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(Profile::open(f.0.clone()).err(), Some(Problem::Storage));
}
