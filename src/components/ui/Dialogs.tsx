import { useEffect, useRef, useState } from "react";

import { Button } from "./Button";
import { Modal } from "./Modal";

export function TextPromptModal({
  open,
  title,
  label,
  initialValue,
  confirmLabel,
  cancelLabel = "Cancel",
  formatError,
  onCancel,
  onConfirm,
}: {
  open: boolean;
  title: string;
  label: string;
  initialValue: string;
  confirmLabel: string;
  cancelLabel?: string;
  formatError?: (error: unknown) => string;
  onCancel: () => void;
  onConfirm: (value: string) => void | Promise<void>;
}) {
  const [value, setValue] = useState(initialValue);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) queueMicrotask(() => inputRef.current?.select());
  }, [open]);

  const submit = async () => {
    const trimmed = value.trim();
    if (!trimmed || busy) return;
    setBusy(true);
    setError(null);
    try {
      await onConfirm(trimmed);
      onCancel();
    } catch (cause) {
      setError(formatError ? formatError(cause) : String(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={busy ? undefined : onCancel}
      title={title}
      size="sm"
      closeLabel={cancelLabel}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <label className="mb-1.5 block text-xs font-medium text-ink-soft" htmlFor="relay-text-prompt">
          {label}
        </label>
        <input
          ref={inputRef}
          id="relay-text-prompt"
          value={value}
          onChange={(event) => setValue(event.target.value)}
          className="h-9 w-full rounded-lg border border-line bg-panel px-3 text-sm text-ink outline-none transition-colors placeholder:text-muted-2 focus:border-accent"
        />
        {error ? (
          <div role="alert" className="mt-2 rounded-lg border border-danger/25 bg-danger-soft px-2.5 py-1.5 text-xs text-danger">
            {error}
          </div>
        ) : null}
        <div className="mt-4 flex justify-end gap-2">
          <Button variant="ghost" onClick={onCancel} disabled={busy}>
            {cancelLabel}
          </Button>
          <Button variant="primary" type="submit" disabled={!value.trim() || busy}>
            {confirmLabel}
          </Button>
        </div>
      </form>
    </Modal>
  );
}

export function ConfirmModal({
  open,
  title,
  body,
  confirmLabel,
  cancelLabel,
  formatError,
  danger = false,
  disabled = false,
  children,
  onCancel,
  onConfirm,
}: {
  open: boolean;
  title: string;
  body: string;
  confirmLabel: string;
  cancelLabel: string;
  formatError?: (error: unknown) => string;
  danger?: boolean;
  disabled?: boolean;
  children?: React.ReactNode;
  onCancel: () => void;
  onConfirm: () => void | Promise<void>;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const confirm = async () => {
    if (busy || disabled) return;
    setBusy(true);
    setError(null);
    try {
      await onConfirm();
      onCancel();
    } catch (cause) {
      setError(formatError ? formatError(cause) : String(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={busy ? undefined : onCancel}
      title={title}
      size="sm"
      closeLabel={cancelLabel}
      footer={
        <>
          <Button variant="ghost" onClick={onCancel} disabled={busy}>
            {cancelLabel}
          </Button>
          <Button
            variant={danger ? "danger" : "primary"}
            onClick={() => void confirm()}
            disabled={busy || disabled}
          >
            {confirmLabel}
          </Button>
        </>
      }
    >
      <p className="text-sm leading-relaxed text-ink-soft">{body}</p>
      {children}
      {error ? (
        <div role="alert" className="mt-3 rounded-lg border border-danger/25 bg-danger-soft px-3 py-2 text-xs text-danger">
          {error}
        </div>
      ) : null}
    </Modal>
  );
}
