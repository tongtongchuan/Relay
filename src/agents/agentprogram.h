#pragma once

#include <QString>

// The same resolution is used by profile discovery and by direct adapter launches.
struct AgentProgram {
    QString executable;
    QString interpreter;
    QString error;

    static AgentProgram resolve(const QString &name, const QString &configured);
};
