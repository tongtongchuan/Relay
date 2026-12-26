use std::{borrow::Cow, fmt::Write, sync::LazyLock};

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use regex::Regex;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::{ExportOptions, ShellLanguage};
use crate::core::history::{HistorySnapshot, fragments::attachment_name};
use crate::core::model::TimelineItemKind as Kind;

pub(super) fn title(history: &HistorySnapshot, lang: ShellLanguage) -> String {
    let title = history.title.trim();
    if title.is_empty() {
        return match lang {
            ShellLanguage::En => "Untitled conversation",
            ShellLanguage::ZhCn => "未命名对话",
        }
        .to_owned();
    }
    redact(title).into_owned()
}

// Only mapped timeline fields reach this serializer. Also mask recognizable
// credentials pasted into text or printed by a selected command.
static CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
            r"(?i)\bbearer[ \t]+[a-z0-9._~+/=-]{6,}|\bsk-[a-z0-9_-]{16,}|",
            // A cookie header contains a name=value pair. A label like
            // "Cookie: oatmeal" is ordinary prose, including in tables.
            r"\b(?:set-cookie|cookie)[ \t]*:[ \t]*[^=;\s]+[ \t]*=[^\r\n]*|",
            r"\bauthorization[ \t]*:[^\r\n]*|",
            r#"\b(?:cookie(?:[ \t]*=|["'][ \t]*:)|"#,
            r#"(?:[a-z0-9_-]*api[_-]?key|(?:[a-z0-9]+[_-])*token|password|authorization|client_secret)["']?[ \t]*[:=])"#,
            r#"[ \t]*(?:(?:bearer|basic)[ \t]+)?(?:"[^"\n]*"|'[^'\n]*'|[^\s,;]+)"#,
        )).expect("constant credential patterns")
});

fn redact(text: &str) -> Cow<'_, str> {
    CREDENTIAL.replace_all(text, "[redacted]")
}

fn redact_typescript(text: &str) -> Cow<'_, str> {
    static ANNOTATION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[\w$]+[ \t]*:[ \t]*(?:string|number|boolean|unknown|any|never|bigint|symbol)(?:\[\])?[})]?$")
            .expect("primitive type annotation")
    });
    CREDENTIAL.replace_all(text, |capture: &regex::Captures<'_>| {
        let matched = &capture[0];
        if ANNOTATION.is_match(matched) {
            matched.to_owned()
        } else {
            "[redacted]".to_owned()
        }
    })
}

fn redact_markdown(text: String) -> String {
    if !CREDENTIAL.is_match(&text) {
        return text;
    }
    // Only real cell boundaries stop header redaction. Pipes inside a log
    // or an escaped cell can be part of the credential itself.
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    for (event, range) in Parser::new_ext(&text, Options::ENABLE_TABLES).into_offset_iter() {
        match event {
            Event::Start(Tag::TableCell) | Event::End(TagEnd::TableCell) => {
                let boundary = if matches!(event, Event::Start(_)) {
                    range.start
                } else {
                    range.end
                };
                out.push_str(&redact(&text[start..boundary]));
                start = boundary;
            }
            Event::Code(_) if CREDENTIAL.is_match(&text[range.clone()]) => {
                let ticks = text[range.clone()]
                    .bytes()
                    .take_while(|&b| b == b'`')
                    .count();
                let inside = range.start + ticks..range.end - ticks;
                out.push_str(&redact(&text[start..range.start]));
                out.push_str(&text[range.start..inside.start]);
                out.push_str(&redact(&text[inside.clone()]));
                out.push_str(&text[inside.end..range.end]);
                start = range.end;
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(language)))
                if matches!(
                    language.split_whitespace().next(),
                    Some("ts" | "tsx" | "typescript")
                ) =>
            {
                out.push_str(&redact(&text[start..range.start]));
                start = range.end;
                out.push_str(&redact_typescript(&text[range]));
            }
            _ => {}
        }
    }
    out.push_str(&redact(&text[start..]));
    out
}

fn timestamp(ms: i64) -> Option<String> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .ok()?
        .format(&Rfc3339)
        .ok()
}

// Only generated labels are escaped. Message bodies retain their Markdown.
fn label(value: &str) -> String {
    let mut result = String::new();
    for ch in redact(value).chars() {
        if r#"\`*_{}[]<>#|~"#.contains(ch) {
            result.push('\\')
        }
        result.push(if ch.is_control() { ' ' } else { ch });
    }
    result
}

fn fence(out: &mut String, language: &str, value: &str) {
    let length = value
        .split(|ch| ch != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let marker = "`".repeat((length + 1).max(3));
    writeln!(out, "{marker}{language}\n{value}").unwrap();
    writeln!(out, "{marker}\n").unwrap();
}

fn body(out: &mut String, value: &str, number: usize) {
    let scoped = super::references::scope(value, number);
    let value = scoped.as_ref();
    out.push_str(value);
    if !value.ends_with('\n') {
        out.push('\n')
    }
    // A list or quote can end its own fenced block. Only close a fence
    // that would actually consume the following top-level role heading.
    if value.contains("```") || value.contains("~~~") {
        let probe = format!("{value}\n\n## next");
        for (event, range) in Parser::new(&probe).into_offset_iter() {
            if matches!(
                event,
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_)))
            ) && range.end > value.len() + 2
            {
                let opening = probe[range].trim_start();
                let marker = if opening.starts_with('~') { '~' } else { '`' };
                out.extend(opening.chars().take_while(|&ch| ch == marker));
                out.push('\n');
                break;
            }
        }
    }
    out.push('\n');
}

pub(super) fn render(
    history: &HistorySnapshot,
    opts: &ExportOptions,
    lang: ShellLanguage,
) -> String {
    let tr = |en: &'static str, zh: &'static str| if lang == ShellLanguage::ZhCn { zh } else { en };
    let mut out = format!("# {}\n\n", label(&title(history, lang)));
    if history.running {
        writeln!(
            out,
            "> {} {}\n",
            tr("In progress · Snapshot at", "会话进行中 · 内容截至"),
            timestamp(history.captured_at_ms).unwrap_or_default()
        )
        .unwrap();
    }
    for (index, item) in history.items.iter().enumerate() {
        let heading = |out: &mut String, name: &str| {
            writeln!(out, "## {name}\n").unwrap();
            if opts.timestamps
                && item.created_at > 0
                && let Some(at) = timestamp(item.created_at)
            {
                writeln!(out, "_{at}_\n").unwrap();
            }
        };
        match &item.kind {
            Kind::UserMessage { text, attachments } => {
                heading(&mut out, tr("User", "用户"));
                if !text.is_empty() {
                    body(&mut out, text, index + 1)
                }
                for name in attachments.iter().filter_map(attachment_name) {
                    writeln!(out, "- **{}** {}", tr("Attachment", "附件"), label(&name)).unwrap();
                }
                if !attachments.is_empty() {
                    out.push('\n')
                }
            }
            Kind::AssistantMessage { text } => {
                heading(&mut out, "Codex");
                body(&mut out, text, index + 1);
            }
            Kind::Plan { text } => {
                heading(&mut out, "Plan");
                body(&mut out, text, index + 1);
            }
            Kind::Reasoning { summary, content } if opts.reasoning => {
                heading(&mut out, tr("Reasoning", "思考记录"));
                if !summary.is_empty() {
                    body(&mut out, summary, index + 1)
                }
                if !content.is_empty() && content != summary {
                    body(&mut out, content, index + 1)
                }
            }
            Kind::CommandExecution {
                command,
                output,
                status,
                ..
            } if opts.tools => {
                heading(&mut out, tr("Command", "命令"));
                writeln!(out, "{}\n", label(status)).unwrap();
                fence(&mut out, "sh", command);
                if let Some(text) = output {
                    fence(&mut out, "text", text)
                }
            }
            Kind::McpToolCall { tool, status, .. }
            | Kind::DynamicToolCall { tool, status, .. }
            | Kind::SubAgentActivity { tool, status, .. }
                if opts.tools =>
            {
                heading(&mut out, tr("Tool call", "工具调用"));
                writeln!(out, "{} · {}\n", label(tool), label(status)).unwrap();
            }
            Kind::FileChange { files, .. } if opts.file_changes => {
                heading(&mut out, tr("File changes", "文件变更"));
                for file in files {
                    writeln!(out, "**{}** · {}\n", label(&file.path), label(&file.kind)).unwrap();
                    fence(&mut out, "diff", &file.diff);
                }
            }
            _ => {}
        }
    }
    redact_markdown(out)
}
