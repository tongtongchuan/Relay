import { describe, expect, it } from "vitest";

import { sampleModels } from "../test/mockIpc";
import { resolveComposerModel } from "./composerOptions";

const [model] = sampleModels;
const defaults = { model: "project", thinking: "xhigh", approvalPreset: null };
const draft = { model: model.id, thinking: null, approvalPreset: null, planMode: true };

describe("first message reasoning", () => {
  it("uses the same supported fallback before and after an incompatible config loads", () => {
    for (const config of [undefined, defaults]) {
      const result = resolveComposerModel(sampleModels, draft, null, config);
      expect(result.effort).toBe("medium");
      expect(result.deliveryOptions).toEqual({ ...draft, thinking: result.effort });
    }
    expect(draft.thinking).toBeNull();
  });

  it("leaves a compatible configured effort inherited and respects a manual selection", () => {
    const config = { ...defaults, thinking: "high" };
    const inherited = resolveComposerModel(sampleModels, draft, null, config);
    expect(inherited.effort).toBe("high");
    expect(inherited.deliveryOptions?.thinking).toBeNull();
    const selected = { ...draft, thinking: "low" };
    const manual = resolveComposerModel(sampleModels, selected, null, defaults);
    expect(manual.effort).toBe("low");
    expect(manual.deliveryOptions).toEqual(selected);
  });

  it("falls back only to advertised levels and never invents a level", () => {
    const limited = { ...model, supportedReasoningEfforts: model.supportedReasoningEfforts.slice(0, 1) };
    const selection = resolveComposerModel([limited], draft, null, defaults);
    expect(selection.effort).toBe("low");
    expect(selection.deliveryOptions?.thinking).toBe("low");
    const none = resolveComposerModel([{ ...model, supportedReasoningEfforts: [] }], draft, null, defaults);
    expect(none.effort).toBeNull();
    expect(none.deliveryOptions?.thinking).toBeNull();
  });

  it("restores project effort when the user returns to the default model", () => {
    const selection = resolveComposerModel(sampleModels, draft, null, defaults);
    const reset = { ...draft, ...selection.changeModel("") };
    const result = resolveComposerModel(sampleModels, reset, null, defaults);
    expect(result.effort).toBe("xhigh");
    expect(result.deliveryOptions).toEqual({ ...draft, model: null });
  });
});
