import { isValidElement, memo, useId, useMemo, type ReactNode, type ComponentProps } from "react";
import Markdown, { type Components } from "react-markdown";
import remarkBreaks from "remark-breaks";
import remarkGfm from "remark-gfm";

import { highlightMatch } from "../lib/highlight";
import { referenceBlocks } from "../lib/referenceBlocks";
import { REFERENCE_LANGUAGE, type SearchHit } from "../lib/ipc";
import { useI18n } from "../i18n";
import { CopyButton } from "./ui/CopyButton";
import "./MarkdownText.css";

function plainCode(node: ReactNode): string {
  if (Array.isArray(node)) return node.map(plainCode).join("");
  if (isValidElement<{ children: ReactNode }>(node)) return plainCode(node.props.children);
  return String(node ?? "");
}

function CodeBlock({ children }: ComponentProps<"pre">) {
  const { t } = useI18n();
  if (!isValidElement<ComponentProps<"code"> & { "data-reference-block"?: boolean }>(children) || children.type !== "code") {
    return <pre>{children}</pre>;
  }

  const reference = children.props["data-reference-block"];
  const language = children.props.className?.replace(/^language-/, "");
  // The Markdown renderer appends a newline even when a fence is still streaming.
  const code = plainCode(children.props.children).replace(/\n$/, "");
  return (
    <div className="overflow-hidden rounded-lg bg-code-bg" data-reference-block={reference}>
      <div data-quote-ignore className="flex items-center justify-between gap-2 py-1 pr-1.5 pl-3 font-mono text-xs text-muted">
        <span className="truncate">{reference ? t("reference.label") : language}</span>
        <CopyButton label={t("timeline.copyCode")} text={code} />
      </div>
      <pre className="overflow-x-auto px-3 pb-3 font-mono text-[13px] leading-relaxed">
        <code className={children.props.className}>{typeof children.props.children === "string" ? code : children.props.children}</code>
      </pre>
    </div>
  );
}

interface MarkdownTextProps {
  hit?: SearchHit;
  userMessage?: boolean;
  text: string;
  onOpenUrl?: (url: string) => void;
}

// A delta for the latest message should not reparse the rest of the conversation.
export const MarkdownText = memo(function MarkdownText({ text, onOpenUrl, hit, userMessage }: MarkdownTextProps) {
  const { t } = useI18n();
  const prefix = useId() + "-";
  const components = useMemo<Components>(() => ({
    pre: CodeBlock,
    // The GFM footnote heading and its aria-describedby references use a fixed ID.
    h2: ({ id, children, className }) => <h2 id={id && prefix + id} className={className}>{children}</h2>,
    table: ({ children }) => (
      <div className="overflow-x-auto">
        <table>{children}</table>
      </div>
    ),
    a: ({ node: _node, href, children, ...props }) => {
      const footnote = href?.startsWith("#" + prefix);
      if (!href || (!footnote && !/^https?:\/\//i.test(href))) {
        return <span title={href || undefined}>{children}</span>;
      }
      return (
        <a
          {...props}
          href={href}
          title={footnote ? undefined : href}
          aria-describedby={props["aria-describedby"] && prefix + props["aria-describedby"]}
          onAuxClick={(event) => event.preventDefault()}
          onClick={(event) => {
            event.preventDefault();
            if (footnote) {
              document.getElementById(href.slice(1))?.scrollIntoView({ block: "nearest" });
            } else {
              onOpenUrl?.(href);
            }
          }}
        >
          {children}
        </a>
      );
    },
    // Never fetch resources referenced by a message just because it was opened.
    img: ({ alt, title }) => <span title={title}>{alt || t("timeline.image")}</span>,
  }), [onOpenUrl, prefix, t]);

  return (
    <div className="markdown-body">
      <Markdown
        rehypePlugins={hit ? [highlightMatch(hit)] : []}
        remarkPlugins={[[remarkGfm, { singleTilde: false }],
          ...(userMessage && text.includes(REFERENCE_LANGUAGE) ? [referenceBlocks(text)] : []),
          remarkBreaks]}
        remarkRehypeOptions={{
          clobberPrefix: prefix,
          footnoteLabel: t("timeline.footnotes"),
          footnoteBackLabel: (index) => t("timeline.footnoteBack", { number: index + 1 }),
        }}
        components={components}
      >
        {text}
      </Markdown>
    </div>
  );
});
