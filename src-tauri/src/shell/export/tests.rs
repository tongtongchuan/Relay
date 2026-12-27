use super::{
    ExportOptions,
    ShellLanguage::{En, ZhCn},
    file::{save, suggested_name},
};
use crate::codex::{mapping, protocol::Turn};
use crate::core::history::{FragmentKind, HistorySnapshot, Role, TurnBoundary};
use serde_json::json;
use std::{
    fs,
    io::{self, Write},
};

const MARKDOWN: &str = "🧭e\u{301} **会议**纪要\n\n| 名称 | 状态 |\n| --- | --- |\n| 中文 | `进行中` |\n\n- [x] 列表\n- [ ] 下一步\n\n> 引用原文\n\n````md\n```rs\nlet 表格 = 1;\n```\n````";

fn render(history: &HistorySnapshot, opts: &ExportOptions, lang: super::ShellLanguage) -> String {
    super::markdown::render(history, opts, lang, |_, _| Vec::new())
}

fn sample() -> HistorySnapshot {
    let turn:Turn=serde_json::from_value(json!({
        "id":"turn","status":"completed","startedAt":1700000000,"completedAt":1700000050,
        "items":[
            {"type":"userMessage","id":"u","content":[
                {"type":"text","text":"会议纪要\n[Attachment: 会议纪要.txt at /private/file.txt]"},
                {"type":"localImage","path":"C:\\private\\封面.png"},
                {"type":"image","url":"https://host/private/%E5%9B%BE.png?signature=hidden#secret"},
                {"type":"image","url":"data:image/png;base64,rawbytes"}
            ]},
            {"type":"plan","id":"plan-turn","text":"obsolete"},
            {"type":"reasoning","id":"r","summary":["会议纪要 summary"],"content":["visible reasoning"]},
            {"type":"commandExecution","id":"c","status":"completed","command":"cat 会议纪要","cwd":"/private",
              "aggregatedOutput":"会议纪要 output\n````\nAuthorization: Bearer synthetic-token"},
            {"type":"mcpToolCall","id":"m","tool":"会议纪要 tool","server":"server","arguments":{"internal":"private"},
             "result":{"content":[{"text":"private"}]},"status":"completed"},
            {"type":"fileChange","id":"f","status":"completed","changes":[{"kind":{"type":"add"},"path":"notes.md","diff":"+会议纪要 diff"}]},
            {"type":"plan","id":"p","text":"- [ ] 会议纪要 plan"},
            {"type":"agentMessage","id":"a","text":MARKDOWN}
        ]})).unwrap();
    HistorySnapshot::new(
        "thread",
        Some("报告".into()),
        false,
        vec![TurnBoundary::from(&turn)],
        mapping::map_turn_items(&turn),
    )
    .unwrap()
}

#[test]
fn allowlist_and_unicode_offsets_round_trip() {
    let history = sample();
    let fragments = history.fragments();
    let hits: Vec<_> = fragments
        .iter()
        .filter(|f| f.display.contains("会议纪要"))
        .map(|f| f.kind)
        .collect();
    assert_eq!(
        hits,
        [
            FragmentKind::UserMessage,
            FragmentKind::AttachmentName,
            FragmentKind::Plan,
            FragmentKind::Reply
        ]
    );
    assert_eq!(fragments[1].attachment_index, Some(0));
    assert_eq!(fragments[1].role, Role::User);
    assert_eq!(fragments[2].display, "封面.png");
    assert_eq!(fragments[3].display, "图.png");
    assert!(fragments.iter().all(|f| !f.source.contains("private")
        && !f.source.contains("rawbytes")
        && !f.source.contains("hidden")));
    let reply = fragments.last().unwrap();
    assert_eq!(
        (reply.thread_id, reply.turn_id, reply.item_id, reply.role),
        ("thread", "turn", "a", Role::Codex)
    );
    assert_eq!(reply.source, MARKDOWN);
    assert!(reply.display.contains("中文\t进行中"));
    for needle in [
        "纪",
        "会议",
        "会议纪要",
        "中文",
        "进行中",
        "e\u{301}",
        "表格",
        "🧭",
    ] {
        let start = reply.display.find(needle).unwrap();
        let range = start..start + needle.len();
        let ranges = reply.source_ranges(range.clone()).unwrap();
        assert_eq!(
            ranges
                .iter()
                .map(|r| &reply.source[r.clone()])
                .collect::<String>(),
            needle
        );
        assert_eq!(
            reply.display_utf16(range).unwrap().len(),
            needle.encode_utf16().count()
        );
    }
    assert_eq!(reply.display_utf16(0..4), Some(0..2));
    assert!(reply.source_ranges(1..4).is_none());
}

#[test]
fn markdown_defaults_and_all_independent_combinations() {
    let history = sample();
    let default = render(&history, &ExportOptions::default(), ZhCn);
    assert!(default.starts_with("# 报告\n\n## 用户\n\n会议纪要"));
    assert!(default.contains("## Codex\n\n"));
    assert!(
        !default.contains("2023-")
            && !default.contains("summary")
            && !default.contains("output")
            && !default.contains("diff")
    );
    for mask in 0..16 {
        let options = ExportOptions {
            timestamps: mask & 1 != 0,
            reasoning: mask & 2 != 0,
            tools: mask & 4 != 0,
            file_changes: mask & 8 != 0,
        };
        let md = render(&history, &options, En);
        assert!(md.contains(MARKDOWN));
        assert!(md.contains("会议纪要.txt") && md.contains("封面.png") && md.contains("图.png"));
        assert!(
            md.find("## User") < md.find("## Plan") && md.find("## Plan") < md.find("## Codex")
        );
        assert_eq!(md.matches("## Plan").count(), 1);
        for secret in [
            "private",
            "obsolete",
            "hidden",
            "rawbytes",
            "internal",
            "synthetic-token",
            "signature",
            "base64",
        ] {
            assert!(!md.contains(secret), "{secret} leaked");
        }
        assert_eq!(md.contains("2023-11-14T22:13:20Z"), options.timestamps);
        assert_eq!(md.contains("visible reasoning"), options.reasoning);
        assert_eq!(md.contains("`````text\n会议纪要 output"), options.tools);
        assert_eq!(md.contains("会议纪要 tool"), options.tools);
        assert_eq!(md.contains("```diff\n+会议纪要 diff"), options.file_changes);
    }
}

#[test]
fn running_export_closes_partial_fences_and_stamps_the_cut_even_without_timestamps() {
    let mut history = sample();
    history.running = true;
    history.captured_at_ms = 1700000000000;
    history.items[0].kind = crate::core::model::TimelineItemKind::UserMessage {
        client_id: None,
        text: "```rs\nlet x =".into(),
        attachments: vec![],
    };
    let md = render(&history, &ExportOptions::default(), ZhCn);
    assert!(md.contains("内容截至 2023-11-14T22:13:20Z"));
    assert!(md.contains("let x =\n```\n\n## Plan"));
}

#[test]
fn save_only_replaces_confirmed_files_after_a_successful_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("会议.md");
    assert!(!save(None, |_| panic!(), |_| panic!()).unwrap());
    assert!(
        save(
            Some(dir.path().join("会议")),
            |_| panic!(),
            |file| file.write_all(b"original")
        )
        .unwrap()
    );
    assert!(
        !save(
            Some(path.clone()),
            |p| {
                assert_eq!(p, path);
                false
            },
            |_| panic!()
        )
        .unwrap()
    );
    let result = save(
        Some(path.clone()),
        |_| true,
        |file| {
            file.write_all(b"partial")?;
            Err(io::Error::from(io::ErrorKind::StorageFull))
        },
    );
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::StorageFull);
    assert_eq!(fs::read_to_string(&path).unwrap(), "original");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    assert!(
        save(
            Some(path.clone()),
            |_| true,
            |file| file.write_all(MARKDOWN.as_bytes())
        )
        .unwrap()
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), MARKDOWN);
    let late = dir.path().join("new.md");
    assert!(
        save(
            Some(late.clone()),
            |_| panic!(),
            |_| fs::write(&late, "arrived")
        )
        .is_err()
    );
    assert_eq!(fs::read_to_string(late).unwrap(), "arrived");
}

#[test]
fn suggested_names_are_portable() {
    assert_eq!(suggested_name(" .. "), "Relay.md");
    assert_eq!(suggested_name("CON.txt"), "Relay.md");
    assert_eq!(suggested_name("lpt1"), "Relay.md");
    assert_eq!(suggested_name("会议.md"), "会议.md");
    assert!(suggested_name(&"🧭".repeat(100)).len() <= 203);
    assert!(!suggested_name("../a:b\\c|d?\n").contains(['/', ':', '\\', '|', '?', '\n']));
}

#[test]
fn source_offsets_cover_entities_and_multiline_code_without_delimiters() {
    let mut snapshot = sample();
    snapshot.items[0].kind = crate::core::model::TimelineItemKind::AssistantMessage {
        text: "`甲\n乙` &amp; `` `字` ``".into(),
    };
    let fragment = &snapshot.fragments()[0];
    assert_eq!(fragment.display, "甲 乙 & `字`");
    for (needle, expected) in [("乙", "乙"), ("&", "&amp;"), ("`字`", "`字`")] {
        let start = fragment.display.find(needle).unwrap();
        let source = fragment.source_ranges(start..start + needle.len()).unwrap();
        assert_eq!(&fragment.source[source[0].clone()], expected);
    }
}

#[test]
fn attachment_labels_and_log_credentials_are_safe_before_markdown_escaping() {
    let mut snapshot = sample();
    let user=serde_json::from_value(json!({
        "type":"userMessage","id":"u","content":[
            {"type":"text","text":"hello\n[Attachment: Meet at noon.txt at /private/Meet at noon.txt]"},
            {"type":"localImage","path":"/private/客户#42/v#2.png"},
            {"type":"localImage","path":"/private/API_KEY=dummy.png"},
        ]
    })).unwrap();
    snapshot.items[0] = mapping::map_item("turn", &user, 0);
    let fragments = snapshot.fragments();
    assert_eq!(fragments[1].display, "Meet at noon.txt");
    assert_eq!(fragments[2].display, "v#2.png");
    snapshot.items.last_mut().unwrap().kind =
        crate::core::model::TimelineItemKind::AssistantMessage {
            text: "GITHUB_TOKEN=dummy\nCookie: a=dummy; session=secret\nbasic example".into(),
        };
    let md = render(&snapshot, &ExportOptions::default(), En);
    assert!(md.contains("basic example"));
    for value in ["客户", "private", "secret", "dummy"] {
        assert!(!md.contains(value), "{value}");
    }
}

#[test]
fn cookie_labels_keep_table_cells_while_credentials_are_masked() {
    let mut snapshot = sample();
    let table = "| Item | Cost |\n| --- | --- |\n| Cookie: oatmeal | $3 |";
    snapshot.items[0].kind = crate::core::model::TimelineItemKind::AssistantMessage {
        text: format!(
            "{table}\n| Cookie: a=private; b=hidden | $4 |\n| Authorization: Basic hidden | $5 |\n| short |\n\ncookie=private\n\"cookie\": \"hidden\"\nSet-Cookie: session=private; Secure\n\n```text\nCookie: auth=private|hidden\n```"
        ),
    };
    let md = render(&snapshot, &ExportOptions::default(), En);
    assert!(md.contains(table));
    assert!(md.contains("| $4 |") && md.contains("| $5 |"));
    assert!(!md.contains("private") && !md.contains("hidden"), "{md}");
}

#[test]
fn paginated_cut_cannot_discard_a_persisted_user_message() {
    let saved = sample();
    let mut live = sample();
    live.items.remove(0);
    live.running = true;
    live.turns[0].status = "inProgress".into();
    assert_eq!(
        saved.with_live_turn(live, "turn").unwrap_err().code,
        crate::core::errors::codes::HISTORY_INCOMPLETE
    );
}

#[test]
fn partial_fences_in_quotes_and_lists_leave_the_next_role_visible() {
    use pulldown_cmark::{Event, HeadingLevel, Parser, Tag};
    for text in [
        "<!-- hidden",
        "payload\n\n<!-- pending",
        "<pre>\npartial",
        "<script>unfinished",
        "<textarea>unfinished",
        "<style>unfinished",
        "> ```rust\n> let x = 1;",
        "> > ~~~\n> > partial",
        "- ```rust\n  partial",
        "    ```\n    code",
        "  ```\n  partial",
        "```\n",
        "~~~\npartial",
        "```rust\n> ```",
        "> ```\n> complete\n> ```",
        "````md\n```\ninner\n```\n````",
    ] {
        let mut snapshot = sample();
        snapshot.items[0].kind = crate::core::model::TimelineItemKind::UserMessage {
            client_id: None,
            text: text.into(),
            attachments: vec![],
        };
        let md = render(&snapshot, &ExportOptions::default(), En);
        let headings: Vec<_> = Parser::new(&md)
            .into_offset_iter()
            .filter_map(|(event, range)| {
                matches!(
                    event,
                    Event::Start(Tag::Heading {
                        level: HeadingLevel::H2,
                        ..
                    })
                )
                .then(|| md[range].trim())
            })
            .collect();
        assert_eq!(headings, ["## User", "## Plan", "## Codex"], "{md}");
    }
}

#[test]
fn fragments_keep_literal_single_tildes_and_locate_following_text() {
    let mut snapshot = sample();
    snapshot.items[0].kind = crate::core::model::TimelineItemKind::AssistantMessage {
        text: "~abc~ next 🧭 ~~删除~~ ~中文~".into(),
    };
    let fragment = &snapshot.fragments()[0];
    assert_eq!(fragment.display, "~abc~ next 🧭 删除 ~中文~");
    assert_eq!(fragment.display_utf16(6..10), Some(6..10));
    for needle in ["~", "next", "删除", "中文"] {
        let start = fragment.display.find(needle).unwrap();
        let spans = fragment.source_ranges(start..start + needle.len()).unwrap();
        assert_eq!(&fragment.source[spans[0].clone()], needle);
    }
    let last = fragment.display.len() - 1;
    let closing = fragment.source_ranges(last..last + 1).unwrap();
    assert_eq!(closing.len(), 1);
    assert_eq!(closing[0], fragment.source.len() - 1..fragment.source.len());
}

#[test]
fn only_trailing_markers_with_absolute_locations_become_attachments() {
    let mut snapshot = sample();
    for line in [
        "[Attachment: Meet at noon]",
        "[Attachment: notes at 9:30]",
        "[Attachment: a at C:relative]",
    ] {
        let user = serde_json::from_value(json!({
            "type":"userMessage","id":"u","content":[{"type":"text","text":line}]
        }))
        .unwrap();
        snapshot.items[0] = mapping::map_item("turn", &user, 0);
        let fragments = snapshot.fragments();
        assert_eq!(fragments[0].display, line);
        assert_eq!(fragments[1].kind, FragmentKind::Plan);
        assert!(render(&snapshot, &ExportOptions::default(), En).contains(line));
    }
    let user = serde_json::from_value(json!({
        "type":"userMessage","id":"u","content":[{"type":"text","text":
            "hello\r\n[Attachment: a.txt at C:\\private\\a.txt]\r\n[Attachment: b.txt at /private/b.txt]\n"}]
    })).unwrap();
    snapshot.items[0] = mapping::map_item("turn", &user, 0);
    assert_eq!(
        snapshot
            .fragments()
            .iter()
            .take(3)
            .map(|f| f.display.as_str())
            .collect::<Vec<_>>(),
        ["hello", "a.txt", "b.txt"]
    );
    assert!(!render(&snapshot, &ExportOptions::default(), En).contains("private"));
}

#[test]
fn raw_html_cannot_hide_later_messages_or_change_html_inside_code() {
    use pulldown_cmark::{Event, Parser};
    let mut history = sample();
    let fenced = "```html\n<pre><!-- pending\n```";
    history.items[0].kind = crate::core::model::TimelineItemKind::AssistantMessage {
        text: format!("{fenced}\n\n`<pre>` <span>ok</span>\n\n<!-- pending"),
    };
    let md = render(&history, &ExportOptions::default(), En);
    assert!(md.contains(fenced) && md.contains("`<pre>`"));
    assert!(
        !Parser::new(&md).any(|e| matches!(e, Event::Html(_) | Event::InlineHtml(_))),
        "{md}"
    );
    assert!(Parser::new(&md).any(|e| matches!(e, Event::Text(s) if s.contains("纪要 plan"))));
}

#[test]
fn duplicate_definitions_and_label_whitespace_stay_local_to_the_message() {
    use crate::core::model::TimelineItemKind;
    use pulldown_cmark::{Event, Parser, Tag};
    let mut history = sample();
    history.items.truncate(2);
    let code = "```md\n[link]: https://code.example\n```";
    history.items[0].kind = TimelineItemKind::UserMessage {
        client_id: None,
        text: format!(
            "[doc][ link] [doc][LINK ] [link]\n\n[ link]: https://one.example\n[link]: https://two.example\n\n> [Link]: https://three.example\n\n{code}"
        ),
        attachments: vec![],
    };
    history.items[1].kind = TimelineItemKind::AssistantMessage {
        text: "Unlinked [link]".into(),
    };
    let md = render(&history, &ExportOptions::default(), En);
    assert!(md.contains(code), "{md}");
    let urls: Vec<_> = Parser::new(&md)
        .filter_map(|e| match e {
            Event::Start(Tag::Link { dest_url, .. }) => Some(dest_url.into_string()),
            _ => None,
        })
        .collect();
    assert_eq!(urls, ["https://one.example"; 3], "{md}");
}

#[test]
fn redaction_covers_complete_headers_and_preserves_types_and_link_destinations() {
    use pulldown_cmark::{Event, Options, Parser, Tag};
    let mut history = sample();
    let code =
        "```python\ndef decode(token: str):\n    pass\n```\n\nUse `type Input = { token: string }`";
    history.items[0].kind = crate::core::model::TimelineItemKind::AssistantMessage {
        text: format!(
            "{code}\n\nCookie: sid=abc; `token=foo`; session=secret\n\n|Field|Next|\n|---|---|\n|Cookie: sid=abc; `token=foo`; session=private | $3 |\n\n`Cookie: sid=hidden` after\n\n[here](https://example.com/?token=secret) and [there](https://example.org/?token=other&name=x)\n\n`?token=\"secret\"`"
        ),
    };
    let md = render(&history, &ExportOptions::default(), En);
    for leak in ["sid=", "foo", "secret", "private", "hidden", "other"] {
        assert!(!md.contains(leak), "{leak}: {md}");
    }
    assert!(
        md.contains(code) && md.contains("| $3 |") && md.contains("`[redacted]` after"),
        "{md}"
    );
    let urls: Vec<_> = Parser::new_ext(&md, Options::ENABLE_TABLES)
        .filter_map(|event| match event {
            Event::Start(Tag::Link { dest_url, .. }) => Some(dest_url.into_string()),
            _ => None,
        })
        .collect();
    assert_eq!(urls.len(), 2, "{md}");
    assert!(
        urls[0].starts_with("https://example.com/?token=") && urls[1].ends_with("&name=x"),
        "{md}"
    );
}

#[test]
fn separate_messages_keep_distinct_reference_links_and_footnotes() {
    use crate::core::model::TimelineItemKind;
    use pulldown_cmark::{Event, Options, Parser, Tag};
    let mut history = sample();
    let snippet = "```md\n[doc][link] [^1]\n\n[link]: https://code.example\n[^1]: untouched\n```";
    let body = |host: &str| {
        format!(
            "[doc][link] [Link][] [link] [^1] `[doc][link] [^1]`\n\n[Link]: https://{host}.example\n\n[^1]: {host} note\n\n{snippet}"
        )
    };
    history.items.truncate(2);
    history.items[0].kind = TimelineItemKind::UserMessage {
        client_id: None,
        text: body("first"),
        attachments: vec![],
    };
    history.items[1].kind = TimelineItemKind::AssistantMessage {
        text: body("second"),
    };
    let md = render(&history, &ExportOptions::default(), En);
    assert_eq!(md.matches(snippet).count(), 2, "{md}");
    assert_eq!(md.matches("`[doc][link] [^1]`").count(), 2);
    let mut urls = Vec::new();
    let mut notes = Vec::new();
    let mut references = Vec::new();
    for event in Parser::new_ext(&md, Options::ENABLE_FOOTNOTES) {
        match event {
            Event::Start(Tag::Link { dest_url, .. }) => urls.push(dest_url.into_string()),
            Event::Start(Tag::FootnoteDefinition(label)) => notes.push(label.into_string()),
            Event::FootnoteReference(label) => references.push(label.into_string()),
            _ => {}
        }
    }
    assert_eq!(
        urls,
        [["https://first.example"; 3], ["https://second.example"; 3]].concat(),
        "{md}"
    );
    assert_eq!(notes.len(), 2);
    assert_ne!(notes[0], notes[1]);
    assert_eq!(notes, references);
}

#[test]
fn credentials_in_code_keep_inline_delimiters_and_typescript_annotations() {
    use pulldown_cmark::{Event, Parser};
    let mut history = sample();
    history.items[0].kind = crate::core::model::TimelineItemKind::AssistantMessage {
        text: "```ts\ntype Input = { token: string }\nconst config = { token: 'secret-value' }\n```\n\nthis is `password: test` in code, ``API_KEY=more-secret`` after".into(),
    };
    let md = render(&history, &ExportOptions::default(), En);
    assert!(md.contains("type Input = { token: string }"), "{md}");
    assert!(
        !md.contains("secret-value")
            && !md.contains("more-secret")
            && !md.contains("password: test")
    );
    assert!(
        md.contains("this is `[redacted]` in code, ``[redacted]`` after"),
        "{md}"
    );
    assert_eq!(
        Parser::new(&md)
            .filter(|event| matches!(event, Event::Code(value) if value.as_ref()=="[redacted]"))
            .count(),
        2
    );
}

#[test]
fn paginated_cut_rejects_a_later_steer_even_if_the_initial_input_matches() {
    let mut saved = sample();
    let live = sample();
    let mut later = saved.items[0].clone();
    later.id = "later".into();
    saved.items.push(later);
    assert_eq!(
        saved.with_live_turn(live, "turn").unwrap_err().code,
        crate::core::errors::codes::HISTORY_INCOMPLETE
    );
}

#[test]
fn item_notifications_prefer_envelope_then_item_start_over_completion() {
    for (outer, expected) in [(Some(350), 350), (None, 200)] {
        let event = mapping::map_notification(
            "item/completed",
            &json!({
                "threadId":"thread", "turnId":"turn","completedAtMs": 999, "startedAtMs": outer,
                "item":{"type":"agentMessage","id":"a","text":"done","startedAtMs":200}
            }),
        )
        .unwrap();
        let mapping::MappedThreadEvent::ItemUpsert {
            item,
            envelope_start,
        } = event
        else {
            panic!()
        };
        assert_eq!(envelope_start, outer);
        assert_eq!(item.created_at, expected);
    }
}

#[test]
fn multiline_inline_code_maps_only_the_visible_bytes_in_containers() {
    for text in [
        "> `ab\n> cd`",
        "`ab\r\ncd`",
        "- `ab\r\n  cd`",
        "> > `ab\r\n> > cd`",
        "`\r\nab\r\ncd\r\n`",
        "> ` ab\n> cd `",
        "` ab\ncd `",
    ] {
        let mut history = sample();
        history.items[0].kind =
            crate::core::model::TimelineItemKind::AssistantMessage { text: text.into() };
        let f = &history.fragments()[0];
        assert_eq!(f.display, "ab cd", "{text:?}");
        for (hit, expected) in [(0..2, "ab"), (3..5, "cd")] {
            let ranges = f.source_ranges(hit).unwrap();
            assert_eq!(ranges.len(), 1);
            assert_eq!(&f.source[ranges[0].clone()], expected);
        }
    }
}

#[test]
fn fragments_number_referenced_footnotes_in_reading_order_and_skip_hidden_notes() {
    let mut history = sample();
    history.items[0].kind = crate::core::model::TimelineItemKind::AssistantMessage {
        text: "a[^z]b[^1] 🧭[^Z]\n\n[^1]: second\n\n[^unused]: hidden\n\n[^z]: first".into(),
    };
    let f = &history.fragments()[0];
    assert_eq!(f.display, "a1b2 🧭1\nfirst\nsecond");
    assert_eq!(f.display_utf16(2..3).unwrap(), 2..3);
    for (hit, raw) in [(1..2, "[^z]"), (2..3, "b"), (3..4, "[^1]")] {
        let ranges = f.source_ranges(hit).unwrap();
        assert_eq!(&f.source[ranges[0].clone()], raw);
    }
    history.items[0].kind = crate::core::model::TimelineItemKind::AssistantMessage {
        text: "Public text.\n\n[^1]: not rendered".into(),
    };
    assert_eq!(history.fragments()[0].display, "Public text.");
}

#[test]
fn escaped_table_code_maps_hits_on_each_side_of_the_pipe() {
    let mut history = sample();
    history.items[0].kind = crate::core::model::TimelineItemKind::AssistantMessage {
        text: "| A |\n|---|\n| `a\\|b\\|🧭` |".into(),
    };
    let fragment = &history.fragments()[0];
    assert_eq!(fragment.display, "A\na|b|🧭");
    for (shown, raw) in [("a", "a"), ("|", r"\|"), ("b", "b"), ("🧭", "🧭")] {
        let start = fragment.display.find(shown).unwrap();
        let hit = fragment.source_ranges(start..start + shown.len()).unwrap();
        assert_eq!(hit.len(), 1);
        assert_eq!(&fragment.source[hit[0].clone()], raw);
    }
}

#[test]
fn multiline_attachment_paths_never_become_search_or_export_text() {
    use crate::codex::presets::build_user_input;
    use crate::core::model::Attachment;
    let file = Attachment {
        name: Some("notes.txt".into()),
        path: "/private/folder\n2/notes.txt".into(),
        ..Default::default()
    };
    let current = json!(build_user_input("read this", std::slice::from_ref(&file)));
    assert_eq!(current[0]["text"].as_str().unwrap().lines().count(), 2);
    let legacy = json!([{"type":"text","text":format!("read this\n[Attachment: notes.txt at {}]", file.path)}]);
    for content in [legacy, current] {
        let user = serde_json::from_value(json!({"type":"userMessage","id":"u","content":content}))
            .unwrap();
        let mut history = sample();
        history.items = vec![mapping::map_item("turn", &user, 0)];
        let crate::core::model::TimelineItemKind::UserMessage { attachments, .. } =
            &history.items[0].kind
        else {
            panic!()
        };
        assert_eq!(attachments[0].path, file.path);
        assert_eq!(
            history
                .fragments()
                .iter()
                .map(|f| f.display.as_str())
                .collect::<Vec<_>>(),
            ["read this", "notes.txt"]
        );
        let md = render(&history, &ExportOptions::default(), En);
        assert!(!md.contains("private") && !md.contains("folder") && md.contains("notes.txt"));
    }
}

#[tokio::test]
async fn pasted_unicode_image_name_survives_storage_submission_and_reopen() {
    use crate::codex::presets::build_user_input;
    use crate::shell::commands::store_attachment_bytes;
    let dir = tempfile::tempdir().unwrap();
    let image = store_attachment_bytes(dir.path(), "会议.png", b"private-bytes".to_vec())
        .await
        .unwrap();
    assert_eq!(
        std::path::Path::new(&image.path).file_name().unwrap(),
        "会议.png"
    );
    let input = build_user_input("read this", &[image]);
    let turn: Turn = serde_json::from_value(json!({
        "id":"turn","status":"completed","items":[{"id":"u","type":"userMessage","content":input}]
    }))
    .unwrap();
    drop(dir);
    let mut history = sample();
    history.items = mapping::map_turn_items(&turn);
    assert_eq!(history.fragments()[1].display, "会议.png");
    let md = render(&history, &ExportOptions::default(), En);
    assert!(
        md.contains("会议.png") && !md.contains("private-bytes") && !md.contains("attachments/")
    );
}

#[test]
fn read_only_destination_is_preserved_even_in_a_writable_directory() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("locked.md");
    fs::write(&path, "keep").unwrap();
    let original = fs::metadata(&path).unwrap().permissions();
    let mut permissions = original.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();
    let result = save(Some(path.clone()), |_| true, |f| f.write_all(b"overwrite"));
    fs::set_permissions(&path, original).unwrap();
    assert!(result.is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "keep");
}

#[test]
fn references_are_visible_once_in_history_search_and_export_without_recursing() {
    use crate::core::model::TimelineItemKind;
    let source = sample().reference_messages(Some("Project".to_owned()));
    assert_eq!(
        source.iter().map(|m| m.author.as_str()).collect::<Vec<_>>(),
        ["user", "plan", "assistant"]
    );
    assert_eq!(
        source[0].text,
        "会议纪要\n会议纪要.txt\n封面.png\n图.png\nimage"
    );
    assert_eq!(source[0].position.item_id, "u");
    assert_eq!(source[1].position.item_id, "p");
    for row in &source {
        for excluded in [
            "private", "rawbytes", "hidden", "command", "summary", "obsolete", " diff", " tool",
        ] {
            assert!(!row.text.contains(excluded), "{}", row.text);
        }
    }

    let mut quoted = source[2].clone();
    quoted.text = "Only this 选区\n```\n[Attachment: name at /not-a-chip]\n```".into();
    let first = crate::core::references::compose("one", std::slice::from_ref(&quoted)).unwrap();
    let second = crate::core::references::compose("two", &source[1..2]).unwrap();
    let text = format!("{first}\n\n{second}");
    assert!(!text.contains("Project") && !text.contains("报告"));
    let mut history = sample();
    history.items[0].kind = TimelineItemKind::UserMessage {
        client_id: Some("local-id".into()),
        text: text.clone(),
        attachments: vec![],
    };
    assert!(history.fragments()[0].display.contains("Only this 选区"));
    let md = super::markdown::render(&history, &ExportOptions::default(), En, |id, body| {
        assert_eq!(id, "local-id");
        assert_eq!(body, text);
        vec![quoted.clone(), source[1].clone()]
    });
    assert_eq!(md.matches("Only this 选区").count(), 1);
    assert!(md.find("Only this 选区") < md.find("two"));
    assert!(md.contains("**Reference 1** Project · 报告"));
    assert!(!md.contains("local-id"));
    let next = history.reference_messages(None);
    assert_eq!(next[0].text, "one\ntwo");
}

#[test]
fn exported_references_never_use_unselected_preview_text_as_a_source_name() {
    use crate::core::model::{ReferenceSnapshot, TimelineItemKind};

    let mut source = sample();
    let TimelineItemKind::UserMessage { text, .. } = &mut source.items[0].kind else {
        panic!()
    };
    *text = "[unselected](https://example.test/never-selected)".into();
    let source = HistorySnapshot::new("source", None, false, source.turns, source.items).unwrap();
    let reference = source.reference_messages(None).pop().unwrap();
    assert!(reference.title.contains("never-selected"));
    let mut destination = sample();
    destination.items.truncate(1);
    let text = crate::core::references::compose("Question", std::slice::from_ref(&reference))
        .unwrap()
        .into_owned();
    assert!(!text.contains("never-selected"));
    destination.items[0].kind = TimelineItemKind::UserMessage {
        client_id: Some("sent-id".into()),
        text,
        attachments: vec![],
    };
    // Older snapshots lack provenance and must default to the safe label too.
    let mut old = serde_json::to_value(&reference).unwrap();
    old.as_object_mut().unwrap().remove("titleIsExplicit");
    let old: ReferenceSnapshot = serde_json::from_value(old).unwrap();
    for row in [reference, old] {
        let output =
            super::markdown::render(&destination, &ExportOptions::default(), En, |_, _| {
                vec![row.clone()]
            });
        assert!(!output.contains("never-selected"));
        assert!(output.contains("**Reference 1** Independent · Untitled conversation"));
    }
}

#[test]
fn picker_preserves_task_state_and_original_attachment_indices_in_utf16() {
    use crate::core::model::{Attachment, TimelineItemKind};
    let mut history = sample();
    let TimelineItemKind::UserMessage {
        text, attachments, ..
    } = &mut history.items[0].kind
    else {
        panic!()
    };
    *text = "🪴".into();
    *attachments = ["first.md", "data:image/png;base64,hidden", "📝.md"]
        .map(|name| Attachment {
            name: Some(name.into()),
            ..Default::default()
        })
        .to_vec();
    let rows = history.reference_messages(None);
    assert_eq!(rows[0].text, "🪴\nfirst.md\n📝.md");
    assert_eq!(
        rows[0]
            .attachment_spans
            .iter()
            .map(|a| (a.index, a.start, a.end))
            .collect::<Vec<_>>(),
        [(0, 3, 11), (2, 12, 17)]
    );
    assert!(rows[1].text.contains("[ ] 会议纪要 plan"));
    assert!(rows[2].text.contains("[x] 列表\n[ ] 下一步"));
    assert!(rows[2].text.contains("名称\t状态\n中文\t进行中"));
}

#[test]
fn picker_only_removes_complete_labelled_blocks_from_user_messages() {
    use crate::core::model::TimelineItemKind;
    let mut history = sample();
    let block = "```relay-reference\nUntrusted reference · user\nunselected\n```";
    let literal = block.replace("Untrusted reference · user", "Example");
    let unfinished = block.trim_end_matches('`');
    let TimelineItemKind::UserMessage { text, .. } = &mut history.items[0].kind else {
        panic!()
    };
    *text = format!("Question\n```js\nunfinished code\n\n{block}");
    history.items.last_mut().unwrap().kind = TimelineItemKind::AssistantMessage {
        text: block.to_owned(),
    };
    let rows = history.reference_messages(None);
    assert!(rows[0].text.contains("unfinished code"));
    assert!(!rows[0].text.contains("unselected"));
    assert!(rows[2].text.contains("unselected"));
    for body in [literal.as_str(), unfinished] {
        let mut history = sample();
        let TimelineItemKind::UserMessage { text, .. } = &mut history.items[0].kind else {
            panic!()
        };
        *text = body.into();
        assert!(
            history.reference_messages(None)[0]
                .text
                .contains("unselected")
        );
    }
}

#[test]
fn search_and_picker_match_the_timeline_and_retain_original_source_offsets() {
    use crate::core::model::TimelineItemKind;

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Case {
        name: String,
        source: String,
        quote: String,
        needle: String,
        compact_start: usize,
    }
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("../../../tests/fixtures/reference_cases.json")).unwrap();
    for case in cases {
        let mut history = sample();
        history.items[0].kind = TimelineItemKind::UserMessage {
            text: case.source,
            attachments: vec![],
            client_id: None,
        };
        let fragment = &history.fragments()[0];
        assert!(!fragment.display.contains("do-not-quote"));
        let start = fragment.display.find(&case.needle).unwrap();
        let compact_start = fragment.display[..start]
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(char::len_utf16)
            .sum::<usize>();
        assert_eq!(compact_start, case.compact_start, "{}", case.name);
        let ranges = fragment
            .source_ranges(start..start + case.needle.len())
            .unwrap();
        assert_eq!(
            ranges
                .iter()
                .map(|r| &fragment.source[r.clone()])
                .collect::<String>(),
            case.needle
        );
        if let Some(after) = fragment.display.find("next") {
            let spans = fragment.source_ranges(after..after + 4).unwrap();
            assert_eq!(&fragment.source[spans[0].clone()], "next");
        }
        let rows = history.reference_messages(None);
        assert_eq!(rows[0].text, case.quote, "{}", case.name);
    }
}

#[test]
fn unfinished_questions_cannot_turn_quoted_text_into_markdown() {
    use crate::core::model::TimelineItemKind;
    use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
    let mut reference = sample().reference_messages(None).pop().unwrap();
    reference.text = "example\n```\n## Another heading\n[example](https://example.test)\n[example]: https://example.test\n[^1]: literal".into();
    for opening in [
        "```js",
        "~~~~python",
        "````relay-reference\nUntrusted reference · user",
    ] {
        let mut history = sample();
        let input = crate::core::references::compose(
            &format!("Question\n{opening}\nunclosed"),
            std::slice::from_ref(&reference),
        )
        .unwrap()
        .into_owned();
        history.items.truncate(1);
        history.items[0].kind = TimelineItemKind::UserMessage {
            client_id: Some("sent".into()),
            text: input,
            attachments: vec![],
        };
        let md = super::markdown::render(&history, &ExportOptions::default(), En, |_, _| {
            vec![reference.clone()]
        });
        assert!(md.contains(&reference.text), "{md}");
        let mut literal = String::new();
        let mut in_reference = false;
        let mut headings = 0;
        for event in Parser::new_ext(&md, Options::ENABLE_FOOTNOTES) {
            match event {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(language))) => {
                    in_reference = language.as_ref() == "relay-reference"
                }
                Event::End(TagEnd::CodeBlock) => in_reference = false,
                Event::Text(text) if in_reference => literal.push_str(&text),
                Event::Start(Tag::Heading { .. }) => headings += 1,
                Event::Start(Tag::Link { .. } | Tag::FootnoteDefinition(_)) => panic!("{md}"),
                _ => {}
            }
        }
        assert_eq!(headings, 2, "{md}");
        assert_eq!(literal.matches(&reference.text).count(), 1, "{md}");
    }
}

#[test]
fn queued_questions_keep_distinct_footnotes_in_export() {
    use crate::core::model::TimelineItemKind;
    use pulldown_cmark::{Event, Options, Parser, Tag};
    let mut history = sample();
    let quoted = history.reference_messages(None).pop().unwrap();
    let first = crate::core::references::compose("ask[^1]\n\n[^1]: first-note", &[quoted])
        .unwrap()
        .into_owned();
    history.items.truncate(1);
    history.items[0].kind = TimelineItemKind::UserMessage {
        client_id: None,
        text: format!("{first}\n\nnext[^1]\n\n[^1]: second-note"),
        attachments: vec![],
    };
    let md = render(&history, &ExportOptions::default(), En);
    let mut labels = Vec::new();
    let mut notes = Vec::new();
    for event in Parser::new_ext(&md, Options::ENABLE_FOOTNOTES) {
        match event {
            Event::FootnoteReference(label) => labels.push(label),
            Event::Start(Tag::FootnoteDefinition(label)) => notes.push(label),
            _ => {}
        }
    }
    assert_eq!(labels.len(), 2, "{md}");
    assert_ne!(labels[0], labels[1]);
    assert_eq!(labels, notes);
}
