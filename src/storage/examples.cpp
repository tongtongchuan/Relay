#include "store.h"
#include <QDateTime>

// These strings are translated when read. Edits remove the sample flag permanently.
void Store::examples() {
    const qint64 now = QDateTime::currentMSecsSinceEpoch();
    constexpr qint64 minute = 60000;
    const auto atlas = addProject("atlas-web", "demo://atlas-web", true);
    const auto orbit = addProject("orbit-api", "demo://orbit-api", true);
    const auto kit = addProject("ui-kit", "demo://ui-kit", true);
    const auto primary = insertWorkspace(atlas, QT_TR_NOOP("优化搜索体验"), "Codex", {}, now);
    addMessage(primary, "user", QT_TR_NOOP("给搜索框加上 300ms 防抖，取消过期请求，并补上测试。"), {}, {}, now - minute);
    addMessage(primary, "terminal", "rg -n 'useSearch|search\\(' src",
               "src/components/SearchBox.tsx:16:  useEffect(() => load(query), [query]);\n"
               "src/hooks/useSearch.ts:11:    search(query).then(setItems);", "completed", now - minute);
    addMessage(primary, "read", "src/hooks/useSearch.ts", "src/hooks/useSearch.ts\nsrc/api/search.ts", "completed", now - minute);
    addMessage(primary, "assistant",
               QT_TR_NOOP("搜索框和 Hook 各自发起了请求。快速输入时，较早的响应可能覆盖最新结果。\n\n我会把请求集中到 `useSearch`，输入变化时清除计时器并取消上一次请求。"),
               {}, {}, now - minute);
    addMessage(primary, "edit", "src/hooks/useSearch.ts", "src/hooks/useSearch.ts\nsrc/api/search.ts\nsrc/api/client.ts", "completed", now);
    addMessage(primary, "edit", "src/components/SearchBox.tsx",
               "src/components/SearchBox.tsx\nsrc/components/SearchResults.tsx", "completed", now);
    addMessage(primary, "terminal", "pnpm vitest run src/hooks/useSearch.test.ts",
               "✓ debounces rapid input\n✓ aborts on unmount\n\n2 passed · 0 failed", "completed", now);
    addMessage(primary, "assistant",
               QT_TR_NOOP("已加上 **300ms 防抖**。连续输入和组件卸载两项测试都通过了。"), {}, {}, now);
    setPatch(primary, demoPatch());
    const auto workspace = session(primary).value("workspace").toLongLong();
    const auto review = insertTab(workspace, "Pi", now - 2 * minute);
    addMessage(review, "user", QT_TR_NOOP("帮我检查搜索请求的取消逻辑。"), {}, {}, now - 3 * minute);
    addMessage(review, "assistant", QT_TR_NOOP("建议把 `AbortSignal` 传给底层请求，并忽略由取消操作引起的 `AbortError`。这样用户继续输入时不会看到错误提示。"),
               {}, {}, now - 2 * minute);
    setPatch(review, demoPatch());
    query("UPDATE workspaces SET selected=? WHERE id=?", {primary, workspace});
    setStatus(workspace, "review");

    auto example = [&](qint64 project, int minutes, const QString &title, const QString &agent,
                       const QString &question, const QString &answer, const QString &status = "open") {
        const auto time = now - minutes * minute;
        const auto id = insertWorkspace(project, title, agent, {}, time);
        addMessage(id, "user", question, {}, {}, time - minute);
        addMessage(id, "assistant", answer, {}, {}, time);
        const auto workspaceId = session(id).value("workspace").toLongLong();
        setStatus(workspaceId, status);
        return workspaceId;
    };
    example(kit, 12, QT_TR_NOOP("补全按钮键盘导航"), "Pi", QT_TR_NOOP("按钮的键盘行为是什么？"),
            QT_TR_NOOP("用 Tab 聚焦，按 Enter 或空格激活。禁用时跳过焦点。"), "review");
    example(atlas, 18, QT_TR_NOOP("重构用户设置页"), "Pi", QT_TR_NOOP("设置页怎么拆分？"),
            QT_TR_NOOP("按职责拆成个人资料、通知偏好和外观三个表单。每个表单独立提交，只保存有变化的字段。"));
    example(orbit, 25, QT_TR_NOOP("新增游标分页接口"), "ACP", QT_TR_NOOP("写个分页请求示例。"),
            QT_TR_NOOP("按更新时间倒序查询，每次取 20 条。\n\n```ts\nconst page = await list({ limit: 20, after: cursor });\n```"));
    example(atlas, 39, QT_TR_NOOP("修复暗色主题闪烁"), "Codex", QT_TR_NOOP("如何消除页面加载时的白屏闪烁？"),
            QT_TR_NOOP("在首屏绘制之前读取本地主题偏好，并同步设置根节点的 `color-scheme`。没有保存偏好时，使用系统主题。"));
    example(kit, 46, QT_TR_NOOP("整理图标组件"), "Codex", QT_TR_NOOP("统一一下图标的尺寸。"),
            QT_TR_NOOP("图标默认使用 16px，跟随文字颜色。工具栏按钮将点击区域扩大到 32px。"));
    pin(example(orbit, 95, QT_TR_NOOP("API 接口文档"), "Codex", QT_TR_NOOP("接口文档还缺哪些内容？"),
                QT_TR_NOOP("需要补充错误响应、游标失效和空结果这三个示例。")), true);
    example(atlas, 125, QT_TR_NOOP("发布 v1.8.0"), "Codex", QT_TR_NOOP("整理更新日志。"),
            QT_TR_NOOP("本次更新改进了键盘导航，修复了页面切换时的滚动位置。"), "done");
    example(orbit, 1440, QT_TR_NOOP("清理旧版路由"), "ACP", QT_TR_NOOP("检查旧版接口调用。"),
            QT_TR_NOOP("所有调用都已经迁移到 `/v2`。"), "done");

    query("UPDATE workspaces SET sampleTitle=1");
    query("UPDATE messages SET sample=1");
}
QString Store::demoPatch() {
    return QString::fromUtf8(R"(diff --git a/src/hooks/useSearch.ts b/src/hooks/useSearch.ts
--- a/src/hooks/useSearch.ts
+++ b/src/hooks/useSearch.ts
@@ -8,9 +8,17 @@
   const [items, setItems] = useState([]);
)" " " R"(
   useEffect(() => {
-    search(query).then(setItems);
+    const ctrl = new AbortController();
+    const timer = setTimeout(() => {
+      search(query, ctrl.signal)
+        .then(setItems)
+        .catch(handleError);
+    }, 300);
)" " " R"(
     return () => {
-      setItems([]);
+      clearTimeout(timer);
+      ctrl.abort();
     };
   }, [query]);
+
+  return items;
diff --git a/src/components/SearchBox.tsx b/src/components/SearchBox.tsx
--- a/src/components/SearchBox.tsx
+++ b/src/components/SearchBox.tsx
@@ -14,5 +14,4 @@
 export function SearchBox() {
   const [query, setQuery] = useState('');
-  const [items, setItems] = useState([]);
-  useEffect(() => load(query), [query]);
+  const items = useSearch(query);
   return <Results items={items} />;
diff --git a/src/hooks/useSearch.test.ts b/src/hooks/useSearch.test.ts
--- a/src/hooks/useSearch.test.ts
+++ b/src/hooks/useSearch.test.ts
@@ -20,2 +20,16 @@
 describe('useSearch', () => {
+  it('debounces rapid input', () => {
+    const hook = mountSearch('a');
+    hook.update('atlas');
+    vi.advanceTimersByTime(300);
+    expect(search).toHaveBeenCalledTimes(1);
+  });
+
+  it('aborts on unmount', () => {
+    const hook = mountSearch('atlas');
+    vi.advanceTimersByTime(300);
+    const signal = search.mock.calls[0][1];
+    hook.unmount();
+    expect(signal.aborted).toBe(true);
+  });
 });
diff --git a/src/api/search.ts b/src/api/search.ts
--- a/src/api/search.ts
+++ b/src/api/search.ts
@@ -3,3 +3,6 @@
-export function search(query: string) {
-  return get('/search', { query });
+export function search(query: string, signal?: AbortSignal) {
+  return get('/search', { query }, { signal });
+}
+export function handleError(error: Error) {
+  if (error.name !== 'AbortError') reportError(error);
 }
diff --git a/src/api/client.ts b/src/api/client.ts
--- a/src/api/client.ts
+++ b/src/api/client.ts
@@ -7,4 +7,4 @@
-export async function get(path, params) {
-  const res = await fetch(url(path, params));
+export async function get(path, params, options = {}) {
+  const res = await fetch(url(path, params), options);
   return res.json();
 }
diff --git a/src/components/SearchResults.tsx b/src/components/SearchResults.tsx
--- a/src/components/SearchResults.tsx
+++ b/src/components/SearchResults.tsx
@@ -5,3 +5,4 @@
 export function Results({items}) {
+  if (!items.length) return null;
   return <ul>{items.map(renderItem)}</ul>;
 }
diff --git a/src/hooks/test/mountSearch.ts b/src/hooks/test/mountSearch.ts
new file mode 100644
--- /dev/null
+++ b/src/hooks/test/mountSearch.ts
@@ -0,0 +1,9 @@
+import { renderHook } from '@testing-library/react';
+import { useSearch } from '../useSearch';
+
+export function mountSearch(initialProps: string) {
+  const { rerender, unmount } = renderHook(useSearch, {
+    initialProps,
+  });
+  return { update: rerender, unmount };
+}
diff --git a/docs/search.md b/docs/search.md
--- a/docs/search.md
+++ b/docs/search.md
@@ -1,2 +1,5 @@
 # Search
-Requests are sent on each keystroke.
+
+The search field waits for 300 ms of inactivity.
+Editing the query cancels any pending request.
+Unmounting the component also clears the timer.
)");
}
