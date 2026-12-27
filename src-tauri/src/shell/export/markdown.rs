use std::{borrow::Cow, fmt::Write, ops::Range, sync::LazyLock};

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};
use regex::Regex;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::{ExportOptions, ShellLanguage};
use crate::core::history::{HistorySnapshot, fragments::attachment_name};
use crate::core::model::{ReferenceSnapshot, TimelineItemKind as Kind};
use crate::core::references::{MessagePart, REFERENCE_LANGUAGE, code_fence, user_parts};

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

fn redact_markdown(text: String) -> String {
    if !CREDENTIAL.is_match(&text) {
        return text;
    }
    static ANNOTATION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[\w$]+[ \t]*:[ \t]*(?:string|number|boolean|unknown|any|never|bigint|symbol|str|int|float|bool|bytes)(?:\[\])?[}):]*$")
            .expect("primitive type annotation")
    });
    // A header starting outside inline code may include the entire code
    // span and more cookies after it. Only constrain a match by its own
    // enclosing cell and code span. Literal pipes in logs are not cells.
    let mut cells = Vec::new();
    let mut code = Vec::new();
    for (event, range) in Parser::new_ext(&text, Options::ENABLE_TABLES).into_offset_iter() {
        match event {
            Event::Start(Tag::TableCell) if !range.is_empty() => cells.push(range),
            Event::Code(_) => {
                let ticks = text[range.clone()]
                    .bytes()
                    .take_while(|&b| b == b'`')
                    .count();
                code.push(range.start + ticks..range.end - ticks);
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(language)))
                if matches!(
                    language.split_whitespace().next(),
                    Some("ts" | "tsx" | "typescript" | "py" | "python")
                ) =>
            {
                code.push(range);
            }
            _ => {}
        }
    }
    let containing = |ranges: &[Range<usize>], offset: usize| {
        ranges
            .get(ranges.partition_point(|r| r.end <= offset))
            .filter(|r| r.contains(&offset))
            .map(|r| r.end)
    };
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    while let Some(found) = CREDENTIAL.find_at(&text, cursor) {
        let start = found.start();
        let code_end = containing(&code, start);
        let mut end = found.end();
        for limit in [code_end, containing(&cells, start)].into_iter().flatten() {
            end = end.min(limit);
        }
        let value = &text[start..end];
        out.push_str(&text[cursor..start]);
        if code_end.is_some() && ANNOTATION.is_match(value) {
            out.push_str(value);
        } else if text[..start].ends_with(['?', '&'])
            && let Some((key, param)) = value.split_once('=')
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            // Redact the parameter value without losing later parameters
            // or consuming the closing delimiter of a Markdown link.
            if !param.starts_with(['"', '\''])
                && let Some(stop) = param.find(['&', '#', ')', '>', ']'])
            {
                end = start + key.len() + 1 + stop;
            }
            write!(out, "{key}=REDACTED").unwrap();
        } else {
            out.push_str("[redacted]");
        }
        cursor = end;
    }
    out.push_str(&text[cursor..]);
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
    let marker = code_fence(value);
    writeln!(out, "{marker}{language}\n{value}").unwrap();
    writeln!(out, "{marker}\n").unwrap();
}

fn body(out: &mut String, value: &str, number: impl std::fmt::Display) {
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
    sources: impl Fn(&str, &str) -> Vec<ReferenceSnapshot>,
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
            Kind::UserMessage {
                text,
                attachments,
                client_id,
            } => {
                heading(&mut out, tr("User", "用户"));
                // Close incomplete Markdown in each question before writing
                // the next excerpt. Never scope labels inside literal text.
                for (part, segment) in user_parts(text).into_iter().enumerate() {
                    match segment {
                        MessagePart::Markdown(range) => {
                            if !range.is_empty() {
                                body(&mut out, &text[range], format_args!("{}-{part}", index + 1))
                            }
                        }
                        MessagePart::Reference { body, .. } => {
                            fence(&mut out, REFERENCE_LANGUAGE, &text[body]);
                        }
                    }
                }
                if let Some(id) = client_id {
                    for (i, source) in sources(id, text).iter().enumerate() {
                        let owner = source
                            .project_name
                            .as_deref()
                            .unwrap_or(tr("Independent", "独立对话"));
                        writeln!(
                            out,
                            "- **{} {}** {} · {}",
                            tr("Reference", "引用"),
                            i + 1,
                            label(owner),
                            if source.title_is_explicit && !source.title.trim().is_empty() {
                                label(&source.title)
                            } else {
                                tr("Untitled conversation", "未命名对话").to_owned()
                            }
                        )
                        .unwrap();
                    }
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
