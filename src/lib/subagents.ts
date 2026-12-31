import type { TimelineItem } from "./ipc";

interface AgentDetails {
  name?: string;
  task?: string;
  status?: string;
  summary?: string;
}

// Codex can report the name, initial assignment and result in three
// separate events, even when a single wait refers to several children.
export function agentDetails(items: TimelineItem[]) {
  const profiles = new Map<string, AgentDetails>();
  for (const { kind } of items) {
    if (kind.type !== "subAgentActivity") continue;
    for (const agent of kind.agents) {
      const previous = profiles.get(agent.threadId);
      profiles.set(agent.threadId, {
        name: agent.name ?? previous?.name,
        task: kind.tool === "spawnAgent" && kind.prompt ? kind.prompt : previous?.task,
        status: agent.status || previous?.status,
        summary: agent.message ?? previous?.summary,
      });
    }
  }
  return profiles;
}
