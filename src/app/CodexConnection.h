#pragma once

#include "WorkspaceModel.h"

namespace relay {

class CodexSession;

// Own the worker lifetime independently of the window.
class CodexConnection final : public WorkspaceModel
{
public:
    explicit CodexConnection(int timeoutMs = 10000, QObject *parent = nullptr);
    ~CodexConnection() override;

private:
    CodexSession *m_session;
};

} // namespace relay
