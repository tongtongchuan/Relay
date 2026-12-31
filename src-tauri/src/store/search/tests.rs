use super::*;
use crate::core::model::{
    Attachment, ConversationTarget, ProjectAddResult, Session, SessionScope, ThreadOptions,
    TimelineItem, TimelineItemKind,
};

fn request(text: &str) -> SearchRequest {
    SearchRequest {
        query: text.into(),
        scope: None,
        include_archived: false,
        category: SearchCategory::All,
        offset: 0,
    }
}

fn setup(store: &Store, path: &str, id: &str) -> i64 {
    let ProjectAddResult::Added { project } =
        store.add_project(path, Some("Research"), None, 0).unwrap()
    else {
        panic!()
    };
    let owner = store
        .resolve_target(&ConversationTarget::project(project.id))
        .unwrap()
        .unwrap();
    store
        .insert_session(&Session::new(
            id.into(),
            &owner,
            ThreadOptions::default(),
            1,
        ))
        .unwrap();
    project.id
}

fn sample(id: &str, text: &str) -> HistorySnapshot {
    use TimelineItemKind::*;
    let items = [
        UserMessage {
            client_id: None,
            text: text.into(),
            attachments: vec![Attachment {
                path: "/excluded/会议纪要_A-1.png".into(),
                ..Default::default()
            }],
        },
        AssistantMessage {
            text: "| x | y |\n|---|---|\n| 会议纪要 | 1 |".into(),
        },
        Plan {
            text: "会议纪要".into(),
        },
        Reasoning {
            summary: "excluded".into(),
            content: "会议纪要".into(),
        },
        CommandExecution {
            command: "excluded".into(),
            cwd: String::new(),
            status: String::new(),
            output: Some("会议纪要".into()),
            exit_code: None,
            duration_ms: None,
        },
        FileChange {
            files: vec![crate::core::model::FileDiff {
                path: "excluded".into(),
                move_path: None,
                kind: "update".into(),
                diff: "会议纪要".into(),
            }],
            status: "会议纪要".into(),
        },
    ]
    .into_iter()
    .enumerate()
    .map(|(n, kind)| TimelineItem {
        phase: None,
        id: n.to_string(),
        turn_id: Some("turn".into()),
        created_at: 1,
        kind,
    })
    .collect();
    HistorySnapshot {
        thread_id: id.into(),
        title: "Notes".into(),
        title_is_explicit: true,
        captured_at_ms: 0,
        running: false,
        turns: vec![],
        items,
    }
}

#[test]
fn local_read_exposes_only_current_visible_index_fragments() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(&root.path().join("relay.db")).unwrap();
    setup(&store, root.path().to_str().unwrap(), "a");
    assert!(store.local_messages("a", 0).unwrap().is_empty());
    store
        .index_history(
            &store.next_search_job().unwrap().unwrap(),
            &sample("a", "saved note"),
        )
        .unwrap();
    let items = store.local_messages("a", 0).unwrap();
    assert_eq!(items[0], "saved note");
    assert!(!items.join("").contains("excluded"));
    assert_eq!(store.local_messages("a", 1).unwrap(), items[1..]);
    store.set_session_missing("a", true).unwrap();
    assert!(store.local_messages("a", 0).unwrap().is_empty());
}

#[test]
fn literal_search_uses_display_offsets_and_scopes_before_grouping() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("relay.db");
    let store = Store::open(&path).unwrap();
    let project = setup(&store, root.path().to_str().unwrap(), "a");
    let sample = sample(
        "a",
        "😀 A **会议**纪要，\u{201c}x-y_z\u{201d} 'a\"b' Cafe\u{301}",
    );
    store
        .index_history(&store.next_search_job().unwrap().unwrap(), &sample)
        .unwrap();
    store.touch_session_opened("a", 10).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    for term in [
        "纪",
        "会议",
        "会议纪要",
        "要，",
        "x-y_z",
        "a\"b",
        "_a-1.PNG",
        "CAFÉ",
    ] {
        let page = store.search(&request(term)).unwrap();
        assert_eq!(page.groups.len(), 1, "{term}");
        let first = page.groups[0].first.as_ref().unwrap();
        assert_eq!(fold(&first.excerpt.text), fold(term));
        if term == "会议纪要" {
            assert!(page.groups[0].more_hits);
            assert_eq!((first.start, first.end, first.compact_start), (5, 9, 3));
            let hits = store.indexed_hits("a", term, 0).unwrap().unwrap();
            assert_eq!(hits.total, 4);
            assert_eq!(hits.hits[1].attachment_index, Some(0));
            assert_eq!(hits.hits[3].item_id, "2");
        }
    }
    for term in ["excluded", "* OR *", "a%b", "A_1", "😀\") OR 1"] {
        assert!(store.search(&request(term)).unwrap().groups.is_empty());
    }
    assert_eq!(store.search(&request("")).unwrap().groups.len(), 1);
    assert_eq!(
        store.search(&request("research")).unwrap().groups[0].project_id,
        Some(project)
    );
    let mut req = request("notes");
    req.category = SearchCategory::Messages;
    assert!(store.search(&req).unwrap().groups.is_empty());
    req = request("会议");
    req.scope = Some(SessionScope::Independent);
    assert!(store.search(&req).unwrap().groups.is_empty());
    req.scope = Some(SessionScope::Project {
        project_id: project,
    });
    store.set_session_archived("a", Some(10)).unwrap();
    assert!(store.search(&req).unwrap().groups.is_empty());
    req.include_archived = true;
    assert!(store.search(&req).unwrap().groups[0].archived);
}

#[test]
fn retry_and_rebuild_leave_the_queue_paused_until_resume() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    setup(&store, root.path().to_str().unwrap(), "a");
    store
        .fail_search_job(&store.next_search_job().unwrap().unwrap())
        .unwrap();
    store.change_index(SearchAction::Pause).unwrap();
    for action in [SearchAction::Retry, SearchAction::Rebuild] {
        store.change_index(action).unwrap();
        let page = store.search(&request("")).unwrap();
        assert!(page.paused);
        assert_eq!((page.pending, page.failed), (1, 0));
        assert!(store.next_search_job().unwrap().is_none());
    }
    store.change_index(SearchAction::Resume).unwrap();
    assert!(store.next_search_job().unwrap().is_some());
}

#[test]
fn visits_reorder_recent_threads_but_neither_title_nor_body_matches() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    setup(&store, root.path().to_str().unwrap(), "a");
    let mut session = store.visible_session("a").unwrap();
    for (id, created, sent) in [("b", 2, Some(4)), ("c", 3, None), ("d", 4, None)] {
        session.thread_id = id.into();
        session.created_at = created;
        session.last_sent_at = sent;
        store.insert_session(&session).unwrap();
    }
    while let Some(job) = store.next_search_job().unwrap() {
        store
            .index_history(&job, &sample(&job.thread_id, "body"))
            .unwrap();
    }
    store.touch_session_opened("c", 9).unwrap();
    store.touch_session_opened("a", 10).unwrap();
    let ids = |term| {
        store
            .search(&request(term))
            .unwrap()
            .groups
            .into_iter()
            .map(|group| group.thread_id.unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(""), ["a", "c"]);
    assert_eq!(ids("notes"), ["b", "d", "c", "a"]);
    assert_eq!(ids("body"), ["b", "d", "c", "a"]);
}

#[test]
fn stale_jobs_are_rejected_even_after_restore_rebuild_and_reregistration() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().to_str().unwrap();
    let store = Store::open_in_memory().unwrap();
    let project = setup(&store, path, "a");
    let job = || store.next_search_job().unwrap().unwrap();
    let old = sample("a", "obsolete");
    let stale = job();
    store.index_history(&stale, &old).unwrap();
    store.remove_project(project).unwrap();
    let query = || store.search(&request("obsolete")).unwrap();
    assert!(query().groups.is_empty());
    store.add_project(path, None, Some(project), 3).unwrap();
    store.index_history(&stale, &old).unwrap();
    assert_eq!(query().pending, 1);
    let stale = job();
    store.change_index(SearchAction::Rebuild).unwrap();
    store.index_history(&stale, &old).unwrap();
    store.change_index(SearchAction::Pause).unwrap();
    assert!(store.next_search_job().unwrap().is_none());
    store.change_index(SearchAction::Resume).unwrap();
    store.fail_search_job(&job()).unwrap();
    assert_eq!(query().failed, 1);
    store.change_index(SearchAction::Retry).unwrap();
    let stale = job();
    store.set_session_missing("a", true).unwrap();
    assert_eq!(query().pending, 0);
    store.set_session_missing("a", false).unwrap();
    store.index_history(&stale, &old).unwrap();
    let stale = job();
    let registered = store.visible_session("a").unwrap();
    store.delete_session("a").unwrap();
    store.insert_session(&registered).unwrap();
    store.index_history(&stale, &old).unwrap();
    store
        .index_history(&job(), &sample("a", "replacement"))
        .unwrap();
    assert!(query().groups.is_empty());
    assert_eq!(
        store.search(&request("replacement")).unwrap().groups.len(),
        1
    );
    store.delete_session("a").unwrap();
    assert!(
        !store
            .conn
            .lock()
            .prepare("SELECT 1 FROM search_fts WHERE search_fts MATCH 'replacement'")
            .unwrap()
            .exists([])
            .unwrap()
    );
}

#[test]
#[ignore = "local synthetic search timing"]
fn search_workload() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workload.db");
    let store = Store::open(&path).unwrap();
    setup(&store, root.path().to_str().unwrap(), "0");
    let mut session = store.visible_session("0").unwrap();
    let start = std::time::Instant::now();
    for n in 0..1000 {
        session.thread_id = n.to_string();
        if n != 0 {
            store.insert_session(&session).unwrap();
        }
        let mut cut = sample(&session.thread_id, "");
        cut.items = (0..100).map(|i| TimelineItem {
        phase: None,
            id: i.to_string(), turn_id: Some("t".into()), created_at: i,
            kind: TimelineItemKind::AssistantMessage {text:format!("整理季度会议纪要及 **Relay** notes 第 {n} 组 / 第 {i} 条，待办 2026_12-27.md")},
        }).collect();
        store
            .index_history(&store.next_search_job().unwrap().unwrap(), &cut)
            .unwrap();
    }
    eprintln!(
        "index {:?}, {} bytes",
        start.elapsed(),
        path.metadata().unwrap().len()
    );
    drop(store);
    let start = std::time::Instant::now();
    let store = Store::open(&path).unwrap();
    eprintln!("reopen {:?}", start.elapsed());
    for term in ["纪", "会议", "会议纪要", "unmatched", "999 组"] {
        let start = std::time::Instant::now();
        let page = store.search(&request(term)).unwrap();
        eprintln!("{} {:?} {} rows", term, start.elapsed(), page.groups.len());
    }
}

#[test]
fn titles_precede_body_hits_and_paging_counts_each_visible_thread_once() {
    use crate::core::model::DirectorySource;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_str().unwrap();
    let store = Store::open_in_memory().unwrap();
    let folder = store
        .register_directory(dir, DirectorySource::User)
        .unwrap();
    let owner = store.directory_location(folder.id).unwrap();
    for i in 0..24 {
        let id = i.to_string();
        let mut session = Session::new(id.clone(), &owner, ThreadOptions::default(), i);
        session.last_opened_at = Some(i);
        if i == 22 {
            session.pin_order = Some(1);
        }
        if i == 23 {
            session.archived_at = Some(23);
        }
        store.insert_session(&session).unwrap();
        let mut cut = sample(&id, "会议 会议");
        if i == 0 {
            cut.title = "会议".into();
        }
        store
            .index_history(&store.next_search_job().unwrap().unwrap(), &cut)
            .unwrap();
    }
    let mut query = request("会议");
    query.scope = Some(SessionScope::Independent);
    let first = store.search(&query).unwrap();
    assert_eq!(first.groups[0].thread_id.as_deref(), Some("0"));
    assert!(first.groups[0].title_match.is_some());
    assert!(first.groups[0].first.is_some());
    assert_eq!(first.groups[1].thread_id.as_deref(), Some("22"));
    assert!(first.has_more);
    query.offset = 20;
    let second = store.search(&query).unwrap();
    assert!(!second.has_more);
    let ids = first
        .groups
        .iter()
        .chain(&second.groups)
        .map(|group| group.thread_id.as_deref().unwrap())
        .collect::<HashSet<_>>();
    assert_eq!(ids.len(), 23);
    assert!(!ids.contains("23"));

    // Replacement, shortening and metadata invalidation must update FTS too.
    store.invalidate_search("22", None).unwrap();
    let mut cut = sample("22", "different");
    cut.items.truncate(1);
    store
        .index_history(&store.next_search_job().unwrap().unwrap(), &cut)
        .unwrap();
    assert_eq!(
        store.indexed_hits("22", "会议", 0).unwrap().unwrap().total,
        1
    );
    assert_eq!(store.search(&request("different")).unwrap().groups.len(), 1);
    store.change_index(SearchAction::Rebuild).unwrap();
    assert_eq!(store.search(&request("different")).unwrap().pending, 23);
    assert!(
        store
            .search(&request("different"))
            .unwrap()
            .groups
            .is_empty()
    );
}

#[test]
fn old_reference_offsets_are_rebuilt_once_even_when_search_was_paused() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("relay.db");
    let store = Store::open(&path).unwrap();
    setup(&store, root.path().to_str().unwrap(), "a");
    let mut history = sample("a", "old");
    history.items.truncate(1);
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("../../../tests/fixtures/reference_cases.json")).unwrap();
    let source = cases[0]["source"].as_str().unwrap();
    history.items[0].kind = TimelineItemKind::UserMessage {
        client_id: None,
        text: source.into(),
        attachments: vec![],
    };
    store
        .index_history(&store.next_search_job().unwrap().unwrap(), &history)
        .unwrap();
    store.change_index(SearchAction::Pause).unwrap();
    {
        let conn = store.conn.lock();
        conn.execute(
            "UPDATE settings SET value='2' WHERE key='search_fragment_format'",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE search_fragments SET display=?1,folded=?2",
            params![source, fold(source)],
        )
        .unwrap();
    }
    drop(store);
    let store = Store::open(&path).unwrap();
    assert!(store.next_search_job().unwrap().is_none());
    assert!(
        store
            .indexed_hits("a", "do-not-quote", 0)
            .unwrap()
            .is_none()
    );
    store.change_index(SearchAction::Resume).unwrap();
    store
        .index_history(&store.next_search_job().unwrap().unwrap(), &history)
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert!(store.next_search_job().unwrap().is_none());
    assert!(
        store
            .search(&request("do-not-quote"))
            .unwrap()
            .groups
            .is_empty()
    );
    let page = store.indexed_hits("a", "unique", 0).unwrap().unwrap();
    assert_eq!(page.hits[0].compact_start, 44);
}
