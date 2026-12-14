#include "demo.h"

Demo::Demo(QString agent, QString examplePatch, QObject *parent)
    : Agent(parent), name(std::move(agent)), patch(std::move(examplePatch)) {
    timer.setInterval(35);
    connect(&timer, &QTimer::timeout, this, [this] {
        emit assistant("reply", answer.mid(offset, 3), false);
        offset += 3;
        if (offset >= answer.size()) {
            timer.stop();
            emit assistant("reply", answer, true);
            emit finished({}, false);
        }
    });
}

QVariantMap Demo::testRequest() {
    return {{"title", tr("请求运行命令")}, {"detail", "pnpm vitest run src/hooks/useSearch.test.ts"},
            {"reason", tr("验证防抖和请求取消是否符合预期。")}};
}

void Demo::start(const Turn &turn) {
    if (turn.prompt.contains("测试") || turn.prompt.contains("test", Qt::CaseInsensitive)) {
        emit approval(testRequest());
    } else if (turn.prompt.contains("代码") || turn.prompt.contains("防抖") ||
               turn.prompt.contains("code", Qt::CaseInsensitive) || turn.prompt.contains("diff", Qt::CaseInsensitive)) {
        emit diff(patch);
        stream(tr("防抖计时器和请求都在清理函数里取消。\n\n```ts\nreturn () => {\n  clearTimeout(timer);\n  ctrl.abort();\n};\n```\n\n点击右侧「变更」里的文件可以逐行查看修改。"));
    } else {
        stream(tr("这是 **%1** 的离线演示。发送「查看代码」可以浏览示例变更，发送「运行测试」可以体验命令审批。\n\n要处理真实任务，请添加本地项目并在设置中检查智能体。").arg(name));
    }
}

void Demo::stream(const QString &text) {
    answer = text;
    timer.start();
}

void Demo::decide(bool accept) {
    emit approval({});
    if (accept) {
        emit activity("tests", "terminal", testRequest()["detail"].toString(),
                      "✓ debounces rapid input\n✓ aborts on unmount\n\n2 passed · 0 failed", "completed");
        stream(tr("两项示例测试均已通过。连续输入只会发出一次请求，组件卸载后会取消未完成的请求。"));
    } else {
        stream(tr("已跳过测试。你仍可以查看文件变更，或发送「运行测试」重新发起审批。"));
    }
}

void Demo::interrupt() {
    timer.stop();
    emit finished({}, true);
}
