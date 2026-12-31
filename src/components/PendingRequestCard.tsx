import { useMemo, useState } from "react";
import {
  Check,
  ExternalLink,
  MessageCircleQuestion,
  Plug,
  ShieldAlert,
  X,
} from "lucide-react";

import { forgetAnswers, requestKey, usePendingAnswers } from "../hooks/usePendingAnswers";
import { FileDiffView } from "./FileDiffView";
import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import { prettyJson } from "../lib/format";
import type { ApprovalChoice, PendingRequest, PendingResponse, TimelineItem, UserQuestion } from "../lib/ipc";
import { Button } from "./ui/Button";
import { Badge } from "./ui/Status";

const KNOWN_DECISIONS = new Set([
  "accept", "acceptForSession", "decline", "cancel",
  "acceptWithExecpolicyAmendment", "applyNetworkPolicyAmendment",
]);

function decisionLabel(decision: string, t: (key: string) => string): string {
  if (KNOWN_DECISIONS.has(decision)) return t(`pending.decision.${decision}`);
  return decision;
}

interface ElicitationOption {
  value: string;
  label: string;
}

type ElicitationFieldType =
  | "string"
  | "number"
  | "integer"
  | "boolean"
  | "select"
  | "multiSelect";

type ElicitationValue = string | number | boolean | string[];
type ElicitationFormValue = string | boolean | string[];

interface ElicitationField {
  name: string;
  label: string;
  description?: string;
  type: ElicitationFieldType;
  options?: ElicitationOption[];
  format?: string;
  sensitive: boolean;
  defaultValue?: ElicitationValue;
  minimum?: number;
  maximum?: number;
  minLength?: number;
  maxLength?: number;
  minItems?: number;
  maxItems?: number;
}

interface ParsedElicitationSchema {
  fields: ElicitationField[];
  required: string[];
  valid: boolean;
}

type ParseResult<T> = { ok: true; value: T } | { ok: false };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function parseConstOptions(value: unknown): ParseResult<ElicitationOption[]> {
  if (!Array.isArray(value) || value.length === 0) return { ok: false };
  const options: ElicitationOption[] = [];
  for (const item of value) {
    if (
      !isRecord(item) ||
      typeof item.const !== "string" ||
      typeof item.title !== "string"
    ) {
      return { ok: false };
    }
    options.push({ value: item.const, label: item.title });
  }
  return { ok: true, value: options };
}

function parseEnumOptions(schema: Record<string, unknown>): ParseResult<ElicitationOption[]> {
  if (!Array.isArray(schema.enum) || schema.enum.length === 0) return { ok: false };
  if (!schema.enum.every((value): value is string => typeof value === "string")) {
    return { ok: false };
  }
  let names: string[] | undefined;
  if (schema.enumNames !== undefined) {
    if (
      !Array.isArray(schema.enumNames) ||
      schema.enumNames.length !== schema.enum.length ||
      !schema.enumNames.every((value): value is string => typeof value === "string")
    ) {
      return { ok: false };
    }
    names = schema.enumNames;
  }
  return {
    ok: true,
    value: schema.enum.map((value, index) => ({
      value,
      label: names?.[index] ?? value,
    })),
  };
}

function parseOptionalNumber(
  schema: Record<string, unknown>,
  key: string,
  integer = false,
): ParseResult<number | undefined> {
  const value = schema[key];
  if (value === undefined) return { ok: true, value: undefined };
  if (typeof value !== "number" || !Number.isFinite(value)) return { ok: false };
  if (integer && (!Number.isInteger(value) || value < 0)) return { ok: false };
  return { ok: true, value };
}

function validateElicitationDefault(
  field: Omit<ElicitationField, "defaultValue">,
  rawDefault: unknown,
): ParseResult<ElicitationValue | undefined> {
  if (rawDefault === undefined) return { ok: true, value: undefined };
  if (field.type === "boolean") {
    return typeof rawDefault === "boolean"
      ? { ok: true, value: rawDefault }
      : { ok: false };
  }
  if (field.type === "number" || field.type === "integer") {
    if (typeof rawDefault !== "number" || !Number.isFinite(rawDefault)) return { ok: false };
    if (field.type === "integer" && !Number.isInteger(rawDefault)) return { ok: false };
    if (field.minimum !== undefined && rawDefault < field.minimum) return { ok: false };
    if (field.maximum !== undefined && rawDefault > field.maximum) return { ok: false };
    return { ok: true, value: rawDefault };
  }
  if (field.type === "multiSelect") {
    if (!Array.isArray(rawDefault) || !rawDefault.every((value) => typeof value === "string")) {
      return { ok: false };
    }
    if (field.minItems !== undefined && rawDefault.length < field.minItems) return { ok: false };
    if (field.maxItems !== undefined && rawDefault.length > field.maxItems) return { ok: false };
    if (rawDefault.some((value) => !field.options?.some((option) => option.value === value))) {
      return { ok: false };
    }
    return { ok: true, value: [...rawDefault] };
  }
  if (typeof rawDefault !== "string") return { ok: false };
  if (field.type === "select" && !field.options?.some((option) => option.value === rawDefault)) {
    return { ok: false };
  }
  if (field.type === "string") {
    if (field.minLength !== undefined && rawDefault.length < field.minLength) return { ok: false };
    if (field.maxLength !== undefined && rawDefault.length > field.maxLength) return { ok: false };
  }
  return { ok: true, value: rawDefault };
}

function parseElicitationField(name: string, raw: unknown): ElicitationField | null {
  if (!isRecord(raw) || typeof raw.type !== "string") return null;
  const base = {
    name,
    label: typeof raw.title === "string" ? raw.title : name,
    sensitive: raw.writeOnly === true || raw.isSecret === true || raw.sensitive === true ||
      raw.format === "password" || /password|passphrase|secret|token|api[-_ ]?key|credential/i.test(name),
    description: typeof raw.description === "string" ? raw.description : undefined,
  };
  let field: Omit<ElicitationField, "defaultValue">;

  if (raw.type === "string") {
    if (raw.oneOf !== undefined) {
      const options = parseConstOptions(raw.oneOf);
      if (!options.ok) return null;
      field = { ...base, type: "select", options: options.value };
    } else if (raw.enum !== undefined) {
      const options = parseEnumOptions(raw);
      if (!options.ok) return null;
      field = { ...base, type: "select", options: options.value };
    } else {
      const minLength = parseOptionalNumber(raw, "minLength", true);
      const maxLength = parseOptionalNumber(raw, "maxLength", true);
      if (!minLength.ok || !maxLength.ok) return null;
      if (
        minLength.value !== undefined &&
        maxLength.value !== undefined &&
        minLength.value > maxLength.value
      ) {
        return null;
      }
      field = {
        ...base,
        type: "string",
        format: typeof raw.format === "string" ? raw.format : undefined,
        minLength: minLength.value,
        maxLength: maxLength.value,
      };
    }
  } else if (raw.type === "number" || raw.type === "integer") {
    const minimum = parseOptionalNumber(raw, "minimum");
    const maximum = parseOptionalNumber(raw, "maximum");
    if (!minimum.ok || !maximum.ok) return null;
    if (
      minimum.value !== undefined &&
      maximum.value !== undefined &&
      minimum.value > maximum.value
    ) {
      return null;
    }
    field = {
      ...base,
      type: raw.type,
      minimum: minimum.value,
      maximum: maximum.value,
    };
  } else if (raw.type === "boolean") {
    field = { ...base, type: "boolean" };
  } else if (raw.type === "array") {
    const items = raw.items;
    if (!isRecord(items)) return null;
    let options: ParseResult<ElicitationOption[]>;
    if (items.enum !== undefined) {
      options = parseEnumOptions(items);
    } else if (items.anyOf !== undefined) {
      options = parseConstOptions(items.anyOf);
    } else {
      return null;
    }
    if (!options.ok) return null;
    const minItems = parseOptionalNumber(raw, "minItems", true);
    const maxItems = parseOptionalNumber(raw, "maxItems", true);
    if (!minItems.ok || !maxItems.ok) return null;
    if (
      minItems.value !== undefined &&
      maxItems.value !== undefined &&
      minItems.value > maxItems.value
    ) {
      return null;
    }
    field = {
      ...base,
      type: "multiSelect",
      options: options.value,
      minItems: minItems.value,
      maxItems: maxItems.value,
    };
  } else {
    return null;
  }

  const defaultValue = validateElicitationDefault(field, raw.default);
  if (!defaultValue.ok) return null;
  return { ...field, defaultValue: defaultValue.value };
}

function parseElicitationSchema(schemaJson: string | null): ParsedElicitationSchema {
  if (!schemaJson) return { fields: [], required: [], valid: false };
  try {
    const parsed: unknown = JSON.parse(schemaJson);
    if (!isRecord(parsed) || parsed.type !== "object" || !isRecord(parsed.properties)) {
      return { fields: [], required: [], valid: false };
    }
    if (
      parsed.required !== undefined &&
      (!Array.isArray(parsed.required) ||
        !parsed.required.every((value): value is string => typeof value === "string"))
    ) {
      return { fields: [], required: [], valid: false };
    }
    const fields: ElicitationField[] = [];
    for (const [name, value] of Object.entries(parsed.properties)) {
      const field = parseElicitationField(name, value);
      if (!field) return { fields: [], required: [], valid: false };
      fields.push(field);
    }
    const required = parsed.required ?? [];
    if (required.some((name) => !fields.some((field) => field.name === name))) {
      return { fields: [], required: [], valid: false };
    }
    return { fields, required, valid: true };
  } catch {
    return { fields: [], required: [], valid: false };
  }
}

function initialElicitationValues(
  schema: ParsedElicitationSchema,
): Record<string, ElicitationFormValue> {
  const values: Record<string, ElicitationFormValue> = {};
  for (const field of schema.fields) {
    if (field.defaultValue === undefined) continue;
    if (field.type === "multiSelect") {
      values[field.name] = [...(field.defaultValue as string[])];
    } else if (field.type === "boolean") {
      values[field.name] = Boolean(field.defaultValue);
    } else if (field.type === "number" || field.type === "integer") {
      values[field.name] = String(field.defaultValue);
    } else {
      values[field.name] = String(field.defaultValue);
    }
  }
  return values;
}

function validateElicitationValues(
  schema: ParsedElicitationSchema,
  values: Record<string, ElicitationFormValue>,
): { ok: true; content: Record<string, unknown> } | { ok: false } {
  const required = new Set(schema.required);
  const content: Record<string, unknown> = {};
  for (const field of schema.fields) {
    const raw = values[field.name];
    if (field.type === "boolean") {
      if (typeof raw === "boolean") content[field.name] = raw;
      else if (required.has(field.name)) content[field.name] = false;
      continue;
    }
    if (field.type === "multiSelect") {
      if (raw === undefined) {
        if (required.has(field.name)) return { ok: false };
        continue;
      }
      const selected = Array.isArray(raw) ? raw : [];
      if (required.has(field.name) && selected.length === 0) return { ok: false };
      if (field.minItems !== undefined && selected.length < field.minItems) return { ok: false };
      if (field.maxItems !== undefined && selected.length > field.maxItems) return { ok: false };
      if (selected.length > 0 || required.has(field.name)) content[field.name] = selected;
      continue;
    }
    const value = typeof raw === "string" ? raw : "";
    if (value.length === 0) {
      if (required.has(field.name)) return { ok: false };
      continue;
    }
    if (field.type === "number" || field.type === "integer") {
      const numeric = Number(value);
      if (!Number.isFinite(numeric)) return { ok: false };
      if (field.type === "integer" && !Number.isInteger(numeric)) return { ok: false };
      if (field.minimum !== undefined && numeric < field.minimum) return { ok: false };
      if (field.maximum !== undefined && numeric > field.maximum) return { ok: false };
      content[field.name] = numeric;
      continue;
    }
    if (
      field.type === "select" &&
      !field.options?.some((option) => option.value === value)
    ) {
      return { ok: false };
    }
    if (field.type === "string") {
      if (field.minLength !== undefined && value.length < field.minLength) return { ok: false };
      if (field.maxLength !== undefined && value.length > field.maxLength) return { ok: false };
    }
    content[field.name] = value;
  }
  return { ok: true, content };
}

function elicitationInputType(
  format: string | undefined,
): "text" | "email" | "url" | "date" | "datetime-local" {
  switch (format) {
    case "email":
      return "email";
    case "uri":
      return "url";
    case "date":
      return "date";
    case "date-time":
      return "datetime-local";
    default:
      return "text";
  }
}

export function PendingRequestCard({
  threadId = "",
  items = [],
  request,
  onRespond,
  onOpenUrl,
}: {
  threadId?: string;
  items?: TimelineItem[];
  request: PendingRequest;
  onRespond: (requestId: string, response: PendingResponse) => Promise<void>;
  onOpenUrl?: (url: string) => void;
}) {
  const { t } = useI18n();
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { kind } = request;
  const memoryKey = requestKey(threadId, request);
  const [answered, setAnswered] = useState(false);
  const change = kind.type === "fileChangeApproval" ? items.find((item) =>
    item.id === kind.itemId && item.turnId === kind.turnId && item.kind.type === "fileChange") : null;
  const files = change?.kind.type === "fileChange" ? change.kind.files : [];

  const respond = async (response: PendingResponse) => {
    if (submitting) return;
    setSubmitting(true);
    setError(null);
    try {
      await onRespond(request.requestId, response);
      forgetAnswers(memoryKey);
      setAnswered(true);
    } catch (cause) {
      setError(errorMessage(cause, t));
    } finally {
      setSubmitting(false);
    }
  };

  const approvalContent =
    kind.type === "commandApproval" ? (
      <div className="space-y-3">
        <div>
          <div className="mb-1 text-[10px] font-medium uppercase tracking-[0.07em] text-muted">
            {t("pending.command")}
          </div>
          <pre className="max-h-36 overflow-auto whitespace-pre-wrap break-all rounded-md bg-code-bg px-3 py-2 font-mono text-[12px] leading-relaxed text-ink">
            {kind.command}
          </pre>
        </div>
        {kind.cwd ? (
          <InfoLine label={t("pending.cwd")} value={kind.cwd} mono />
        ) : null}
        {kind.reason ? <InfoLine label={t("pending.reason")} value={kind.reason} /> : null}
        <DecisionRow decisions={kind.decisions} submitting={submitting} onDecision={(decision) => void respond({ kind: "approval", decision })} />
      </div>
    ) : kind.type === "fileChangeApproval" ? (
      <div className="space-y-3">
        {kind.reason ? <InfoLine label={t("pending.reason")} value={kind.reason} /> : null}
        <InfoLine label={t("pending.grantRoot")} value={kind.grantRoot || t("pending.noGrantRoot")} mono />
        <div className="divide-y divide-line">
          {files.map((file, index) => <FileDiffView key={index} file={file} defaultOpen={false} />)}
        </div>
        {(!files.length || files.some((file) => !file.diff.trim())) &&
          <p className="text-xs text-warning">{t("pending.noDiff")}</p>}
        <DecisionRow decisions={kind.decisions} submitting={submitting} onDecision={(decision) => void respond({ kind: "approval", decision })} />
      </div>
    ) : kind.type === "permissionsApproval" ? (
      <div className="space-y-3">
        {kind.reason ? <InfoLine label={t("pending.reason")} value={kind.reason} /> : null}
        <InfoLine label={t("pending.cwd")} value={kind.cwd} mono />
        <div>
          <div className="mb-1 text-[10px] font-medium uppercase tracking-[0.07em] text-muted">
            {t("pending.permissions")}
          </div>
          <pre className="max-h-44 overflow-auto rounded-md bg-code-bg px-3 py-2 font-mono text-[11px] leading-relaxed text-ink-soft">
            {prettyJson(kind.permissionsJson)}
          </pre>
        </div>
        <DecisionRow
          decisions={kind.decisions}
          submitting={submitting}
          onDecision={(decision) =>
            void respond({ kind: "permissions", decision, scope: null })
          }
        />
      </div>
    ) : kind.type === "userInput" ? (
      <UserInputForm
        memoryKey={memoryKey}
        threadId={threadId}
        questions={kind.questions}
        submitting={submitting}
        onSubmit={(answers) => void respond({ kind: "userInput", answers })}
      />
    ) : (
      <ElicitationForm
        memoryKey={memoryKey}
        threadId={threadId}
        request={kind}
        submitting={submitting}
        onOpenUrl={onOpenUrl}
        onSubmit={(action, contentJson) =>
          void respond({ kind: "elicitation", action, contentJson, metaJson: null })
        }
      />
    );

  const title =
    kind.type === "commandApproval"
      ? t("pending.approvalTitle")
      : kind.type === "fileChangeApproval"
        ? t("pending.fileApprovalTitle")
        : kind.type === "permissionsApproval"
          ? t("pending.permissionsTitle")
          : kind.type === "userInput"
            ? t("pending.userInputTitle")
            : t("pending.elicitationTitle");

  const Icon =
    kind.type === "userInput"
      ? MessageCircleQuestion
      : kind.type === "mcpElicitation"
        ? Plug
        : ShieldAlert;

  return (
    <section
      className="relay-fade-in my-3 border-l-2 border-ink py-1 pl-5"
      aria-label={title}
    >
      <header className="mb-3 flex items-center gap-2.5">
        <div className="shrink-0 text-ink">
          <Icon className="h-4 w-4" aria-hidden="true" />
        </div>
        <h3 className="min-w-0 flex-1 text-[13px] font-semibold text-ink">{title}</h3>
        {kind.type === "userInput" && !kind.isBlocking ? (
          <Badge>{t("pending.nonBlocking")}</Badge>
        ) : (
          <Badge tone="warning">{t("pending.blocking")}</Badge>
        )}
      </header>
      {answered ? <p role="status" className="text-xs text-muted">{t("pending.answerSent")}</p> : approvalContent}
      {error ? (
        <div role="alert" className="mt-3 rounded-lg border border-danger/25 bg-danger-soft px-3 py-2 text-xs text-danger">
          {error}
        </div>
      ) : null}
    </section>
  );
}

function InfoLine({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="flex gap-2 text-xs leading-relaxed">
      <span className="w-20 shrink-0 text-muted">{label}</span>
      <span className={`min-w-0 flex-1 break-all text-ink-soft ${mono ? "font-mono text-[11px]" : ""}`}>
        {value}
      </span>
    </div>
  );
}

function DecisionRow({
  decisions,
  submitting,
  onDecision,
}: {
  decisions: ApprovalChoice[];
  submitting: boolean;
  onDecision: (decision: string) => void;
}) {
  const { t } = useI18n();
  if (decisions.length === 0) {
    return <div className="text-xs text-muted">{t("pending.noDecisions")}</div>;
  }
  return (
    <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
      {decisions.map(({ id, kind, description }) => {
        const primary = kind === "accept";
        const danger = kind === "decline";
        return (
          <Button
            key={id}
            variant={primary ? "primary" : danger ? "secondary" : "ghost"}
            size="sm"
            disabled={submitting}
            onClick={() => onDecision(id)}
            className={description ? "h-auto max-w-full flex-col whitespace-normal py-2" : danger ? "text-danger" : undefined}
          >
            {decisionLabel(kind, t)}
            {description && <code className="break-all text-left">{description}</code>}
          </Button>
        );
      })}
    </div>
  );
}

function questionValue(
  question: UserQuestion,
  selected: string | undefined,
  other: string | undefined,
): string {
  if (other?.trim()) return other.trim();
  return selected?.trim() ?? "";
}

function UserInputForm({
  memoryKey,
  threadId,
  questions,
  submitting,
  onSubmit,
}: {
  memoryKey: string;
  threadId: string;
  questions: UserQuestion[];
  submitting: boolean;
  onSubmit: (answers: Array<{ questionId: string; answers: string[] }>) => void;
}) {
  const { t } = useI18n();
  const sensitive = questions.filter((question) => question.isSecret).map((question) => question.id);
  const [selected, setSelected] = usePendingAnswers<Record<string, string>>(memoryKey, threadId, "selected", {}, sensitive);
  const [other, setOther] = usePendingAnswers<Record<string, string>>(memoryKey, threadId, "other", {}, sensitive);
  const [validation, setValidation] = useState<string | null>(null);

  const submit = () => {
    const answers = questions.map((question) => ({
      questionId: question.id,
      answers: [questionValue(question, selected[question.id], other[question.id])],
    }));
    if (answers.some((answer) => !answer.answers[0])) {
      setValidation(t("pending.answerRequired"));
      return;
    }
    setValidation(null);
    onSubmit(answers);
  };

  return (
    <div className="space-y-4">
      {questions.map((question, index) => {
        const selectedValue = selected[question.id] ?? "";
        const otherValue = other[question.id] ?? "";
        const inputId = `relay-question-${question.id}`;
        return (
          <fieldset key={question.id} className="space-y-2">
            <legend className="sr-only">{question.question}</legend>
            <div className="flex items-start gap-2">
              <span className="mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-md bg-panel-2 text-[10px] font-semibold text-muted">
                {index + 1}
              </span>
              <div className="min-w-0">
                <div className="text-[11px] font-medium uppercase tracking-[0.05em] text-muted">
                  {question.header}
                </div>
                <div className="mt-0.5 text-[13px] leading-relaxed text-ink">
                  {question.question}
                </div>
              </div>
            </div>

            {question.options.length > 0 ? (
              <div className="grid gap-1.5 pl-7">
                {question.options.map((option) => {
                  const active = selectedValue === option.label && !otherValue.trim();
                  return (
                    <button
                      key={option.label}
                      type="button"
                      aria-pressed={active}
                      onClick={() => {
                        setSelected((current) => ({ ...current, [question.id]: option.label }));
                        setOther((current) => ({ ...current, [question.id]: "" }));
                      }}
                      className={`rounded-xl border px-3 py-2 text-left transition-colors ${
                        active
                          ? "border-accent bg-accent-soft/70 text-ink"
                          : "border-line bg-panel-2/40 text-ink-soft hover:border-line-strong hover:bg-panel-2"
                      }`}
                    >
                      <div className="flex items-center gap-2 text-xs font-medium">
                        <span
                          className={`flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-full border ${
                            active ? "border-accent bg-accent" : "border-line-strong"
                          }`}
                        >
                          {active ? <Check className="h-2.5 w-2.5 text-panel" aria-hidden="true" /> : null}
                        </span>
                        {option.label}
                      </div>
                      {option.description ? (
                        <div className="mt-1 pl-5 text-[11px] leading-relaxed text-muted">
                          {option.description}
                        </div>
                      ) : null}
                    </button>
                  );
                })}
              </div>
            ) : null}

            {question.isOther || question.options.length === 0 ? (
              <div className="pl-7">
                <label htmlFor={inputId} className="sr-only">
                  {question.question}
                </label>
                <input
                  id={inputId}
                  type={question.isSecret ? "password" : "text"}
                  autoComplete="off"
                  value={otherValue}
                  onChange={(event) => {
                    setOther((current) => ({ ...current, [question.id]: event.target.value }));
                    if (event.target.value) {
                      setSelected((current) => ({ ...current, [question.id]: "" }));
                    }
                  }}
                  placeholder={
                    question.isSecret
                      ? t("pending.secretPlaceholder")
                      : question.options.length > 0
                        ? t("pending.otherPlaceholder")
                        : t("pending.answerPlaceholder")
                  }
                  className="h-9 w-full rounded-lg border border-line bg-panel px-3 text-xs text-ink outline-none placeholder:text-muted-2 focus:border-accent"
                />
              </div>
            ) : null}
          </fieldset>
        );
      })}
      {validation ? <div className="text-xs text-danger">{validation}</div> : null}
      <div className="flex justify-end">
        <Button variant="primary" size="sm" disabled={submitting || questions.length === 0} onClick={submit}>
          {submitting ? t("pending.submitting") : t("pending.submit")}
        </Button>
      </div>
    </div>
  );
}

function ElicitationForm({
  memoryKey,
  threadId,
  request,
  submitting,
  onOpenUrl,
  onSubmit,
}: {
  memoryKey: string;
  threadId: string;
  request: Extract<PendingRequest["kind"], { type: "mcpElicitation" }>;
  submitting: boolean;
  onOpenUrl?: (url: string) => void;
  onSubmit: (action: string, contentJson: string | null) => void;
}) {
  const { t } = useI18n();
  const schema = useMemo(() => parseElicitationSchema(request.schemaJson), [request.schemaJson]);
  const sensitive = schema.fields.filter((field) => field.sensitive).map((field) => field.name);
  const [values, setValues] = usePendingAnswers(memoryKey, threadId, "form", initialElicitationValues(schema), sensitive);
  const [rawJson, setRawJson] = useState("");
  const [validation, setValidation] = useState<string | null>(null);

  if (request.mode === "url") {
    return (
      <div className="space-y-3">
        <div className="text-[13px] leading-relaxed text-ink">{request.message}</div>
        {request.url ? (
          <button
            type="button"
            onClick={() => onOpenUrl?.(request.url as string)}
            className="flex w-full items-center gap-2 rounded-lg border border-line bg-panel-2/50 px-3 py-2 text-left font-mono text-[11px] text-accent-ink transition-colors hover:bg-panel-2"
          >
            <span className="min-w-0 flex-1 truncate">{request.url}</span>
            <ExternalLink className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          </button>
        ) : null}
        <div className="flex justify-end gap-2">
          <Button variant="ghost" size="sm" disabled={submitting} onClick={() => onSubmit("cancel", null)}>
            {t("pending.decision.cancel")}
          </Button>
          <Button variant="ghost" size="sm" disabled={submitting} onClick={() => onSubmit("decline", null)}>
            {t("pending.decision.decline")}
          </Button>
          <Button variant="primary" size="sm" disabled={submitting} onClick={() => onSubmit("accept", null)}>
            {t("pending.decision.accept")}
          </Button>
        </div>
      </div>
    );
  }

  const submit = () => {
    if (!schema.valid) {
      if (rawJson.trim()) {
        try {
          JSON.parse(rawJson);
        } catch {
          setValidation(t("pending.formInvalidJson"));
          return;
        }
      }
      setValidation(null);
      onSubmit("accept", rawJson.trim() || null);
      return;
    }
    const validationResult = validateElicitationValues(schema, values);
    if (!validationResult.ok) {
      setValidation(t("pending.formInvalidValue"));
      return;
    }
    setValidation(null);
    onSubmit("accept", JSON.stringify(validationResult.content));
  };

  return (
    <div className="space-y-3">
      {request.serverName ? (
        <InfoLine label={t("pending.server")} value={request.serverName} />
      ) : null}
      <div className="text-[13px] leading-relaxed text-ink">{request.message}</div>
      {schema.valid ? (
        <div className="space-y-3 rounded-xl border border-line bg-panel-2/35 p-3">
          {schema.fields.map((field) => {
            const inputId = `relay-elicit-${field.name}`;
            if (field.type === "boolean") {
              return (
                <label key={field.name} className="flex items-start gap-2 text-xs text-ink-soft">
                  <input
                    id={inputId}
                    type="checkbox"
                    checked={values[field.name] === true}
                    onChange={(event) =>
                      setValues((current) => ({
                        ...current,
                        [field.name]: event.target.checked,
                      }))
                    }
                    className="mt-0.5 accent-[var(--accent)]"
                  />
                  <span>
                    <span className="font-medium text-ink">{field.label}</span>
                    {field.description ? (
                      <span className="mt-0.5 block text-[11px] text-muted">{field.description}</span>
                    ) : null}
                  </span>
                </label>
              );
            }
            if (field.type === "multiSelect") {
              const selected = Array.isArray(values[field.name])
                ? (values[field.name] as string[])
                : [];
              return (
                <fieldset key={field.name} className="space-y-1.5">
                  <legend className="text-xs font-medium text-ink-soft">{field.label}</legend>
                  {field.description ? (
                    <div className="text-[11px] text-muted">{field.description}</div>
                  ) : null}
                  <div className="grid gap-1.5">
                    {field.options?.map((option) => (
                      <label
                        key={option.value}
                        className="flex items-center gap-2 rounded-lg border border-line bg-panel px-2.5 py-1.5 text-xs text-ink-soft"
                      >
                        <input
                          type="checkbox"
                          checked={selected.includes(option.value)}
                          onChange={(event) =>
                            setValues((current) => {
                              const currentValues = Array.isArray(current[field.name])
                                ? (current[field.name] as string[])
                                : [];
                              const nextValues = event.target.checked
                                ? [...new Set([...currentValues, option.value])]
                                : currentValues.filter((value) => value !== option.value);
                              return { ...current, [field.name]: nextValues };
                            })
                          }
                          className="accent-[var(--accent)]"
                        />
                        <span>{option.label}</span>
                      </label>
                    ))}
                  </div>
                </fieldset>
              );
            }
            const fieldValue = values[field.name];
            const textValue = typeof fieldValue === "string" ? fieldValue : "";
            return (
              <div key={field.name}>
                <label htmlFor={inputId} className="mb-1 block text-xs font-medium text-ink-soft">
                  {field.label}
                </label>
                {field.description ? (
                  <div className="mb-1.5 text-[11px] text-muted">{field.description}</div>
                ) : null}
                {field.type === "select" && field.options?.length ? (
                  <select
                    id={inputId}
                    value={textValue}
                    onChange={(event) =>
                      setValues((current) => ({ ...current, [field.name]: event.target.value }))
                    }
                    className="h-9 w-full rounded-lg border border-line bg-panel px-3 text-xs text-ink outline-none focus:border-accent"
                  >
                    <option value="">—</option>
                    {field.options.map((option) => (
                      <option key={option.value} value={option.value}>
                        {option.label}
                      </option>
                    ))}
                  </select>
                ) : (
                  <input
                    id={inputId}
                    autoComplete="off"
                    type={field.sensitive ? "password" :
                      field.type === "number" || field.type === "integer"
                        ? "number"
                        : elicitationInputType(field.format)
                    }
                    min={field.minimum}
                    max={field.maximum}
                    step={
                      field.type === "integer" ? 1 : field.type === "number" ? "any" : undefined
                    }
                    minLength={field.minLength}
                    maxLength={field.maxLength}
                    value={textValue}
                    onChange={(event) =>
                      setValues((current) => ({ ...current, [field.name]: event.target.value }))
                    }
                    className="h-9 w-full rounded-lg border border-line bg-panel px-3 text-xs text-ink outline-none focus:border-accent"
                  />
                )}
              </div>
            );
          })}
        </div>
      ) : (
        <div className="space-y-2">
          <div className="text-xs font-medium text-ink-soft">{t("pending.formTitle")}</div>
          <div className="text-[11px] text-muted">{t("pending.formUnavailable")}</div>
          <label htmlFor="relay-elicit-raw" className="sr-only">
            {t("pending.formRawJson")}
          </label>
          <textarea
            id="relay-elicit-raw"
            value={rawJson}
            onChange={(event) => setRawJson(event.target.value)}
            placeholder={t("pending.formRawJson")}
            rows={4}
            className="w-full resize-y rounded-lg border border-line bg-panel px-3 py-2 font-mono text-xs text-ink outline-none focus:border-accent"
          />
        </div>
      )}
      {validation ? <div className="text-xs text-danger">{validation}</div> : null}
      <div className="flex justify-end gap-2">
        <Button variant="ghost" size="sm" disabled={submitting} onClick={() => onSubmit("cancel", null)}>
          <X className="h-3.5 w-3.5" aria-hidden="true" />
          {t("pending.decision.cancel")}
        </Button>
        <Button variant="ghost" size="sm" disabled={submitting} onClick={() => onSubmit("decline", null)}>
          {t("pending.decision.decline")}
        </Button>
        <Button variant="primary" size="sm" disabled={submitting} onClick={submit}>
          {submitting ? t("pending.submitting") : t("pending.decision.accept")}
        </Button>
      </div>
    </div>
  );
}
