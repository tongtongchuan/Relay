import type { ApprovalPreset, CodexDefaults, DraftOptions, ModelInfo, ThreadSnapshot } from "./ipc";

export const approvalPresets: readonly ApprovalPreset[] = [
  "codexDefault", "readOnly", "workspaceWrite", "autoReview", "fullAccess",
];

function supports(model: ModelInfo, effort: string | null | undefined) {
  return model.supportedReasoningEfforts.some((level) => level.reasoningEffort === effort);
}

function catalogEffort(model: ModelInfo) {
  const preferred = model.defaultReasoningEffort;
  return supports(model, preferred) ? preferred : model.supportedReasoningEfforts[0]?.reasoningEffort ?? null;
}

function resolveEffort(
  model: ModelInfo | undefined,
  options: DraftOptions | undefined,
  inherited: string | null | undefined,
  isDraft: boolean,
) {
  if (options?.thinking) return { effort: options.thinking, deliveryOptions: options };
  if (!model || supports(model, inherited)) return { effort: inherited, deliveryOptions: options };

  // The project model inherits its configuration even if the catalog is stale.
  // An undefined effort means the project configuration hasn't loaded.
  if (isDraft && !options?.model && inherited !== null) {
    return { effort: inherited, deliveryOptions: options };
  }

  const effort = catalogEffort(model);
  // Only pin a fallback for a manual model selection. Keep the draft itself
  // unmodified so returning to the project model restores its configured effort.
  const deliveryOptions = isDraft && options?.model && effort && inherited !== null
    ? { ...options, thinking: effort }
    : options;
  return { effort, deliveryOptions };
}

export function resolveComposerModel(
  models: ModelInfo[],
  options: DraftOptions | undefined,
  snapshot: ThreadSnapshot | null,
  defaults?: CodexDefaults,
) {
  const find = (id: string) => models.find((m) => m.id === id || m.model === id);
  const override = options?.model;
  const id = override ?? (snapshot ? snapshot.effectiveModel : defaults?.model);
  const model = id ? find(id) : models.find((m) => m.isDefault && !m.hidden) ?? models.find((m) => !m.hidden);
  const inherited = snapshot ? snapshot.effectiveReasoningEffort : defaults?.thinking;

  function changeModel(value: string) {
    const next = value ? find(value) : undefined;
    if (!next) return { model: value || null, thinking: null };
    if (options?.thinking && supports(next, options.thinking)) {
      return { model: value, thinking: options.thinking };
    }
    // A live thread applies the edit directly. Drafts resolve the fallback at
    // submission so later config reads and restored drafts use the same rule.
    const thinking = snapshot && !supports(next, inherited) ? catalogEffort(next) : null;
    return { model: value, thinking };
  }

  return {
    modelValue: override && model && !model.hidden ? model.id : override ?? "",
    modelLabel: snapshot || defaults || override ? model?.displayName ?? id : undefined,
    reasoningOptions: model?.supportedReasoningEfforts ?? [],
    // Unknown for a model that is not in the list.
    supportsImages: model?.supportsImages,
    ...resolveEffort(model, options, inherited, !snapshot),
    changeModel,
  };
}
