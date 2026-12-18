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

    fn save(&self, input: ProviderInput) -> Provider {
        self.open()
            .save_provider(input)
            .unwrap()
            .providers
            .pop()
            .unwrap()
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
        text_only_models: vec![],
        name: " Example ".into(),
        base_url: "HTTPS://Example.org/v1/".into(),
        key: Some("synthetic-secret".into()),
        models: vec!["  model-a  ".into(), "model-b".into(), "model-a".into()],
    }
}

#[test]
fn chat_index_only_keeps_recovery_data_and_rejects_unknown_workspaces() {
    let f = Fixture::new();
    assert_eq!(json!(f.open().chats().unwrap())["chats"], json!([]));
    let workspace = f.open().add_workspace(&f.0).unwrap().selected.unwrap();
    let mut index: serde_json::Value =
        serde_json::from_str(include_str!("../../../tests/chat-index.json")).unwrap();
    for chat in index["chats"].as_array_mut().unwrap() {
        chat["workspaceId"] = json!(workspace);
    }
    let mut input = index.clone();
    input["chats"][0]["exchanges"] = json!([{"text":"completed message"}]);
    f.open()
        .save_chats(serde_json::from_value(input).unwrap())
        .unwrap();
    let stored = f.0.join("chats.json");
    #[cfg(unix)]
    check_unix(&fs::metadata(&stored).unwrap(), 0o600).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(&stored).unwrap()).unwrap(),
        index
    );
    let mut invalid = index.clone();
    invalid["chats"][0]["workspaceId"] = json!(Uuid::new_v4());
    assert_eq!(
        f.open()
            .save_chats(serde_json::from_value(invalid).unwrap()),
        Err(Problem::MissingWorkspace)
    );
    assert_eq!(json!(f.open().chats().unwrap()), index);
    index["chats"][0]["draft"] = json!("new draft");
    f.open()
        .save_chats(serde_json::from_value(index.clone()).unwrap())
        .unwrap();
    assert_eq!(json!(f.open().chats().unwrap()), index);
}

#[test]
fn settings_and_credentials_have_separate_lifetimes() {
    let f = Fixture::new();
    let first = f.save(provider());
    let public = json!(f.open().settings());
    assert_eq!(
        public,
        json!({"selected":null,"workspaces":[],"providers":[{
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
    let renamed = f.save(edit());
    assert_eq!(renamed.id, first.id);
    assert_eq!(f.keys(), saved);

    let rotated = f.save(ProviderInput {
        key: Some(" rotation ".into()),
        ..edit()
    });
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
    let replaced = f.save(ProviderInput {
        key: Some("new-key".into()),
        ..changed()
    });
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
    let first = f.save(provider());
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
    let p = f.save(provider());
    let cwd = f.0.join("中文 folder");
    fs::create_dir(&cwd).unwrap();
    let w = f
        .open()
        .add_workspace(&cwd)
        .unwrap()
        .workspaces
        .pop()
        .unwrap();
    assert_eq!(
        f.open().add_workspace(&cwd.join(".")).unwrap().selected,
        Some(w.id)
    );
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
    let p = f.save(provider());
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

#[test]
fn selection_survives_reopening_and_provider_changes_without_reordering_workspaces() {
    let f = Fixture::new();
    let root = f.open();
    let (a, b) = (f.0.join("A"), f.0.join("B"));
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    let first = root.add_workspace(&a).unwrap().selected.unwrap();
    let second = f.open().add_workspace(&b).unwrap().selected.unwrap();
    assert_ne!(first, second);
    assert_eq!(f.open().settings().selected, Some(second));
    let selected = f.open().select_workspace(first).unwrap();
    assert_eq!(selected.workspaces[1].id, second);
    assert_eq!(selected.selected, Some(first));
    assert_eq!(f.open().settings().selected, Some(first));
    let saved = f.open().save_provider(provider()).unwrap();
    assert_eq!(saved.selected, Some(first));
    let removed = f.open().remove_provider(saved.providers[0].id).unwrap();
    assert_eq!(removed.selected, Some(first));
    assert!(removed.providers.is_empty());
    assert_eq!(json!(removed), json!(f.open().settings()));
    assert_eq!(
        f.open().select_workspace(Uuid::new_v4()).err(),
        Some(Problem::MissingWorkspace)
    );
    assert_eq!(f.open().settings().selected, Some(first));
    let picked = f.open().add_workspace(&b).unwrap();
    assert_eq!(picked.workspaces.len(), 2);
    assert_eq!(picked.selected, Some(second));
    assert_eq!(f.open().settings().selected, Some(second));
}

#[test]
fn old_profiles_restore_the_last_added_workspace_until_the_first_selection() {
    let f = Fixture::new();
    let first = Uuid::new_v4();
    let last = Uuid::new_v4();
    drop(f.open());
    let old =
        json!({"providers":[], "workspaces":[{"id":first,"path":"a"},{"id":last,"path":"b"}]});
    write_private(&f.0.join("settings.json"), old.to_string().as_bytes()).unwrap();
    assert_eq!(f.open().settings().selected, Some(last));
    f.open().select_workspace(first).unwrap();
    assert_eq!(f.open().settings().selected, Some(first));
}

const PICTURE: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

#[test]
fn clipboard_images_check_dimensions_and_buffer_length_before_encoding() {
    let f = Fixture::new();
    let profile = f.open();
    let limits: serde_json::Value =
        serde_json::from_str(include_str!("../../../src/image-limits.json")).unwrap();
    let side = limits["maxSide"].as_u64().unwrap() as u32;
    let row = vec![0; side as usize * 4];
    let id = profile.store_rgba(side, 1, &row).unwrap();
    let png = profile.image(id).unwrap();
    assert!(png.starts_with("data:image/png;base64,"));
    assert_eq!(profile.store_image(&png).unwrap(), id);
    for (width, height) in [(side + 1, 1), (1, side + 1), (0, 1)] {
        let pixels = vec![0; (width * height * 4) as usize];
        assert_eq!(
            profile.store_rgba(width, height, &pixels),
            Err(Problem::InvalidImage)
        );
    }
    assert_eq!(
        profile.store_rgba(1, 1, &[0; 3]),
        Err(Problem::InvalidImage)
    );
}

#[test]
fn validated_images_survive_restart_until_the_draft_or_recovery_is_cleared() {
    let f = Fixture::new();
    let workspace = f.open().add_workspace(&f.0).unwrap().selected.unwrap();
    let id = f.open().store_image(PICTURE).unwrap();
    assert_eq!(f.open().image(id).unwrap(), PICTURE);
    let path = f.0.join("images").join(id.to_string());
    assert_eq!(
        f.open().import_drop(std::slice::from_ref(&path)).unwrap(),
        vec![id]
    );
    assert_eq!(f.open().attachments(&[id; 5]), Err(Problem::ImageLimit));
    for field in [
        json!({"images":[id]}),
        json!({"recovery":{"images":[id],"text":"","items":[]}}),
    ] {
        let mut chat = json!({"workspaceId":workspace,"id":1,"draft":""});
        chat.as_object_mut()
            .unwrap()
            .extend(field.as_object().unwrap().clone());
        let index = json!({"active":1,"chats":[chat]});
        f.open()
            .save_chats(serde_json::from_value(index).unwrap())
            .unwrap();
        let _ = f.open().chats().unwrap();
        assert_eq!(f.open().image(id).unwrap(), PICTURE);
        assert!(
            !fs::read_to_string(f.0.join("chats.json"))
                .unwrap()
                .contains("base64")
        );
    }
    f.open().save_chats(ChatIndex::default()).unwrap();
    f.open().chats().unwrap();
    assert_eq!(f.open().image(id), Err(Problem::MissingImage));
}

#[test]
fn invalid_or_changed_images_cannot_be_sent() {
    let f = Fixture::new();
    for input in [
        "file:///tmp/example",
        "https://example.org",
        "data:image/png;base64,AAAA",
        &PICTURE.replace("png", "jpeg"),
        "data:image/svg+xml;base64,PHN2Zz4=",
    ] {
        assert_eq!(f.open().store_image(input), Err(Problem::InvalidImage));
    }
    assert_eq!(
        f.open().store_bytes(&vec![0; 2 * 1024 * 1024 + 1]),
        Err(Problem::ImageLimit)
    );
    let id = f.open().store_image(PICTURE).unwrap();
    let path = f.0.join("images").join(id.to_string());
    fs::write(path, b"replaced").unwrap();
    assert_eq!(f.open().attachments(&[id]), Err(Problem::InvalidImage));
    assert_eq!(f.open().store_image(PICTURE).unwrap(), id);
}
