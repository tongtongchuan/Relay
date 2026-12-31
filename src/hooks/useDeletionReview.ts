import { useMutation, useQueries, useQueryClient } from "@tanstack/react-query";

import { sessionTarget, targetKey } from "../lib/conversations";
import { useIpc } from "../lib/ipc/context";
import { queryKeys } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { idleBlocker, useThreadStore, type ThreadReplica } from "../stores/threadStore";
import { flushTarget } from "./useComposerInput";

// An archived or missing conversation may have no live replica. Inspect
// the local records at confirmation time, without resuming Codex.
export function useDeletionReview(
  ids: string[],
  { missing = false, replicas, confirmed = true }: {
    missing?: boolean; replicas?: Record<string, ThreadReplica>; confirmed?: boolean;
  } = {},
) {
  const ipc = useIpc();
  const submitting = useAppStore((state) => state.submittingTargets);
  const drafts = useAppStore((state) => state.drafts);
  const threads = useThreadStore((state) => replicas ?? state.threads);
  const busy = ids.some((id) =>
    submitting.has(targetKey(sessionTarget(id))) || idleBlocker(threads[id]));
  const queries = useQueries({
    queries: (confirmed && !busy ? ids : []).map((id) => ({
      queryKey: ["unsent", id, missing],
      queryFn: async () => {
        if (!missing) await flushTarget(ipc, sessionTarget(id));
        return ipc.threadUnsent(id);
      },
      gcTime: 0,
      retry: false,
    })),
  });
  const failed = queries.filter((row) => row.isError);
  return {
    busy,
    pending: queries.some((row) => row.isFetching),
    error: failed[0]?.error,
    retry: () => failed.forEach((row) => void row.refetch()),
    unsent: queries.some(({ data }) => data && (data[0].length || data[1].length)) ||
      ids.some((id) => drafts[targetKey(sessionTarget(id))] || threads[id]?.snapshot.queue.length),
    content: missing ? queries[0]?.data : undefined,
  };
}

export function useRecoverUnsent(threadId?: string) {
  const ipc = useIpc();
  const client = useQueryClient();
  return useMutation({
    mutationKey: ["recover-unsent", threadId],
    mutationFn: () => ipc.recoverUnsent(threadId!),
    onSuccess: (target) => {
      useAppStore.getState().setDraftPresent(targetKey(target), true);
      void client.invalidateQueries({ queryKey: queryKeys.heldDrafts(target) });
      void client.invalidateQueries({ queryKey: queryKeys.draftTargets });
    },
  });
}
