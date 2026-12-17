#include "CodexConnection.h"
#include "CodexSession.h"

#include <QThread>

#include <atomic>

namespace relay {
namespace {

quint64 nextConnectionId()
{
    static std::atomic<quint64> next = 0;
    return ++next;
}

} // namespace

CodexConnection::CodexConnection(int timeoutMs, QObject *parent)
    : WorkspaceModel(nextConnectionId(), parent), m_session(new CodexSession(timeoutMs))
{
    auto *io = new QThread;
    io->setObjectName("Codex I/O");
    m_session->moveToThread(io);
    connect(io, &QThread::finished, m_session, &QObject::deleteLater);
    connect(io, &QThread::finished, io, &QObject::deleteLater);
    connect(io, &QThread::finished, this, &WorkspaceModel::stopped);
    connect(this, &WorkspaceModel::command, m_session, &CodexSession::execute);
    connect(m_session, &CodexSession::stateChanged, this, &WorkspaceModel::applyState);
    connect(m_session, &CodexSession::turnUpdated, this, &WorkspaceModel::applyTurnUpdate);
    connect(m_session, &CodexSession::approvalRaised, this, &WorkspaceModel::showApproval);
    io->start();
}

CodexConnection::~CodexConnection()
{
    // The worker reaps the child asynchronously even if the window is already gone.
    if (!quitting())
        QMetaObject::invokeMethod(m_session, &CodexSession::shutdown, Qt::QueuedConnection);
}

} // namespace relay
