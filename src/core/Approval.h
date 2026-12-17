#pragma once

#include <QString>

namespace relay {

inline constexpr int MaxApprovalRecords = 4096;

enum class ApprovalKind { Command, FileChange, Permissions, Elicitation, Legacy, Unknown };
enum class Decision { Decline, Cancel, NoPermissions, Abort, Unsupported };

// Optional fields stay empty when the server supplies no usable association.
// Request deduplication remains local to the originating RPC connection.
struct ApprovalOrigin {
    QString threadId;
    QString turnId;
    QString itemId;
};

struct Approval {
    ApprovalKind kind;
    bool canDecline = true;
    bool canCancel = false;

    // Relay has no interactive approval UI yet. Never grant access implicitly.
    Decision decision() const
    {
        switch (kind) {
        case ApprovalKind::Command:
        case ApprovalKind::FileChange:
            if (canDecline)
                return Decision::Decline;
            return canCancel ? Decision::Cancel : Decision::Unsupported;
        case ApprovalKind::Permissions: return Decision::NoPermissions;
        case ApprovalKind::Elicitation: return Decision::Decline;
        case ApprovalKind::Legacy: return Decision::Abort;
        case ApprovalKind::Unknown: return Decision::Unsupported;
        }
        return Decision::Unsupported;
    }
};

} // namespace relay
