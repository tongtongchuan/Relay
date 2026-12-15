#include "stdioagent.h"

#include "agentprogram.h"
#include <QDir>
#include <utility>

StdioAgent::StdioAgent(QString name, QString executable, QObject *parent)
    : Agent(parent), name(std::move(name)), executable(std::move(executable)) {
    editTimer.setSingleShot(true);
    editTimer.setInterval(100);
    connect(&editTimer, &QTimer::timeout, this, &StdioAgent::publishEdits);
    timeout.setSingleShot(true);
    connect(&timeout, &QTimer::timeout, this, [this] {
        if (state == Stopping)
            finish();
        else if (state == Starting)
            finish(tr("%1 timed out. Check the CLI sign-in and workspace configuration.").arg(this->name));
    });
    connect(&transport, &StdioTransport::started, this, &StdioAgent::connected);
    connect(&transport, &StdioTransport::received, this, &StdioAgent::receive);
    connect(&transport, &StdioTransport::failed, this, &StdioAgent::transportFailed);
    connect(&transport, &StdioTransport::closed, this, [this] {
        state = Ended;
        emit finished(finalError, interrupted);
    });
}

void StdioAgent::transportFailed(StdioTransport::Failure failure, const QString &detail) {
    using Failure = StdioTransport::Failure;
    switch (failure) {
    case Failure::Launch:
        return finish(tr("Could not start %1.\n%2").arg(name, detail));
    case Failure::Communication:
        return finish(tr("Could not communicate with %1.\n%2").arg(name, detail));
    case Failure::Write:
        return finish(tr("Could not send a request to %1.").arg(name));
    case Failure::FrameTooLarge:
        return finish(tr("A message from %1 was too large.").arg(name));
    case Failure::InvalidFrame:
        return finish(tr("%1 returned invalid JSONL data.").arg(name));
    case Failure::UnexpectedExit:
        return finish(tr("%1 exited unexpectedly (%2). Check the launch arguments, sign-in status, and session settings.").arg(name, detail));
    }
}

void StdioAgent::launch(const Turn &input, const QStringList &arguments) {
    if (state != Idle)
        return;
    turn = input;
    if (!QDir::isAbsolutePath(turn.directory) || !QDir(turn.directory).exists()) {
        finish(tr("The workspace folder could not be found. Reopen the folder."));
        return;
    }
    const auto program = AgentProgram::resolve(name, executable);
    if (!program.error.isEmpty()) {
        finish(program.error);
        return;
    }
    state = Starting;
    timeout.start(60000);
    if (program.interpreter.isEmpty())
        transport.start(program.executable, arguments, turn.directory);
    else
        transport.start(program.interpreter, QStringList{program.executable} + arguments, turn.directory);
}

void StdioAgent::ready() {
    if (state == Starting) {
        state = Running;
        timeout.stop();
    }
}

void StdioAgent::ask(const QJsonValue &id, ApprovalCard card, const Object &accept,
                     const Object &decline, const Object &cancel) {
    approvals.enqueue({id, std::move(card), accept, decline, cancel});
    if (approvals.size() == 1)
        showNext();
}

void StdioAgent::showNext() {
    // Only presentation is language-dependent. IDs and all three replies stay unchanged.
    QVariantMap card;
    if (!approvals.isEmpty()) {
        card = approvals.head().render();
        card.insert("canAccept", !approvals.head().accept.isEmpty());
    }
    emit approval(card);
}

void StdioAgent::retranslate() {
    if (!approvals.isEmpty() && (state == Starting || state == Running))
        showNext();
}

void StdioAgent::resolved(const QJsonValue &id) {
    for (int i = 0; i < approvals.size(); ++i) {
        if (approvals.at(i).id == id) {
            approvals.removeAt(i);
            if (i == 0)
                showNext();
            return;
        }
    }
}

void StdioAgent::decide(bool accept) {
    if ((state != Starting && state != Running) || approvals.isEmpty() || (accept && approvals.head().accept.isEmpty()))
        return;
    const auto choice = approvals.dequeue();
    reply(choice.id, accept ? choice.accept : choice.decline);
    showNext();
}

void StdioAgent::interrupt() {
    if (state == Starting || state == Idle) {
        finish({}, true);
    } else if (state == Running) {
        state = Stopping;
        timeout.start(5000);
        if (!approvals.isEmpty()) {
            while (!approvals.isEmpty()) {
                const auto choice = approvals.dequeue();
                reply(choice.id, choice.cancel);
            }
            showNext();
        }
        cancel();
    }
}

void StdioAgent::editsChanged() {
    if (!editTimer.isActive())
        editTimer.start();
}

void StdioAgent::publishEdits() {
    editTimer.stop();
    if (edits.pending())
        emit diff(edits.snapshot());
    if (edits.limited() && !reportedLimit) {
        reportedLimit = true;
        emit activity({}, "info", tr("Changes in this turn exceeded the limit. Some files are missing from session changes."), {}, "completed");
    }
}

void StdioAgent::finish(const QString &error, bool canceled) {
    if (state == Closing || state == Ended)
        return;
    interrupted = canceled || stopping();
    finalError = interrupted ? QString() : error;
    state = Closing;
    timeout.stop();
    publishEdits();
    if (!approvals.isEmpty()) {
        approvals.clear();
        showNext();
    }
    transport.close();
}
