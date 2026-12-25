import type { ConversationTarget, Project, SessionScope } from "./ipc";

export const projectTarget = (projectId: number) => ({ kind: "newProject", projectId } as const);
export const sessionTarget = (threadId: string) => ({ kind: "session", threadId } as const);
export const independentTarget = { kind: "newIndependent" } as const;

export function sessionScope(projectId: number | null): SessionScope {
  return projectId === null ? { kind: "independent" } : { kind: "project", projectId };
}

export function targetKey(target: ConversationTarget) {
  switch (target.kind) {
    case "newIndependent": return "newIndependent";
    case "newProject": return `newProject:${target.projectId}`;
    case "session": return `session:${target.threadId}`;
  }
}

export function primaryPath(project: Project) {
  const primary = project.folders.find((folder) => folder.projectId === project.id && folder.id === project.primaryFolderId);
  if (!primary) throw new Error("Missing primary folder");
  return primary.path;
}
