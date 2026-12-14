#pragma once

#include "agents/agent.h"

namespace AgentRegistry {
// Discovery is local and side-effect free. It does not launch a CLI or check credentials.
QVariantMap describe(const QString &name, const QString &executable = {}, const QString &arguments = {});

// Each instance owns one turn. Even an invalid configuration reports via Agent::finished.
Agent *create(const QString &name, const QString &executable = {}, const QString &arguments = {},
              QObject *parent = nullptr);
}
