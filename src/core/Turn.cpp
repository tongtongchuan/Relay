#include "Turn.h"

#include <QSet>

#include <algorithm>
#include <utility>

namespace relay {
namespace {

constexpr qsizetype MaxEarlyEvents = 1024;
constexpr qsizetype MaxItems = 256;
constexpr qsizetype MaxText = 512 * 1024;

} // namespace

TurnPhase Turn::phase() const
{
    if (!active())
        return m_uncertain ? TurnPhase::Unconfirmed : TurnPhase::Idle;
    return m_id.isEmpty() ? TurnPhase::Sending : TurnPhase::Running;
}

void Turn::begin(const TurnSource &source)
{
    Q_ASSERT(!active() && source.request);
    m_source = source;
    m_uncertain = false;
}

void Turn::reject(const TurnSource &source, Issue issue)
{
    if (active() && source == m_source && m_id.isEmpty())
        finish(issue == Issue::SendRejected ? TurnStatus::Failed : TurnStatus::Unconfirmed, issue);
}

void Turn::confirm(const TurnSource &source, const TurnEvent &reply)
{
    if (!active() || source != m_source || !m_id.isEmpty())
        return;
    m_id = reply.turnId;
    emit updated({index(TurnStatus::InProgress), TurnUpdate::Kind::Accepted});

    // Only the matching acknowledgement binds a turn. A completion may have
    // crossed it in flight, in which case reconcile the two snapshots together.
    const auto early = std::exchange(m_early, {});
    m_earlyCount = m_earlySize = 0;
    for (const auto &event : early) {
        if (!active())
            return;
        if (event.turnId != m_id)
            continue;
        if (event.terminal()) {
            complete(event, &reply);
            return;
        }
        dispatch(event);
    }
    if (active())
        dispatch(reply);
}

void Turn::receive(const TurnSource &source, const TurnEvent &event)
{
    if (!active() || source != m_source || (!m_id.isEmpty() && event.turnId != m_id))
        return;
    if (!event.terminal() && event.items.isEmpty())
        return;
    if (!m_id.isEmpty()) {
        dispatch(event);
        return;
    }
    m_earlyCount += event.items.size() + int(event.terminal());
    for (const auto &item : event.items)
        m_earlySize += item.text.size();
    if (m_earlyCount > MaxEarlyEvents || m_earlySize > MaxText) {
        finish(TurnStatus::Unconfirmed, Issue::EarlyLimit);
        return;
    }
    m_early.append(event);
}

void Turn::dispatch(const TurnEvent &event)
{
    if (event.terminal()) {
        complete(event);
        return;
    }
    if (merge(m_items, event, Mode::Live) != Merge::Stopped && m_items.changed)
        emit pending();
}

Turn::Items::Coverage Turn::Items::coverage(const TurnEvent &event) const
{
    QSet<QString> ids;
    qsizetype matched = 0;
    for (const auto &item : event.items) {
        if (event.items.size() > 1) {
            if (ids.contains(item.id))
                return Coverage::Conflict;
            ids.insert(item.id);
        }
        const auto existing = entries.constFind(item.id);
        if (existing == entries.cend())
            continue;
        if (existing->info.kind != item.kind)
            return Coverage::Conflict;
        ++matched;
    }
    return event.full && matched == entries.size() ? Coverage::Full : Coverage::Partial;
}

void Turn::Items::applyOrder(const TurnEvent &event)
{
    QStringList next;
    for (const auto &item : event.items)
        next.append(item.id);
    if (order != next) {
        order = std::move(next);
        changed = reordered = true;
    }
}

void Turn::complete(const TurnEvent &event, const TurnEvent *reply)
{
    auto next = m_items;
    const auto result = merge(next, event, Mode::Completion);
    if (result == Merge::Stopped)
        return;
    if (reply) {
        const bool preserve = result == Merge::Ordered && !reply->terminal();
        if (merge(next, *reply, preserve ? Mode::FillGaps : Mode::Completion) == Merge::Stopped)
            return;
    }
    if (!checkSize(next.textSize))
        return;
    m_items = std::move(next);
    if (reply && reply->terminal() && reply->status != event.status) {
        emit invalidMessage();
        const bool failed = event.status == TurnStatus::Failed || reply->status == TurnStatus::Failed;
        finish(failed ? TurnStatus::Failed : TurnStatus::Interrupted,
               failed ? Issue::ConflictingFailure : Issue::ConflictingInterruption);
    } else if (event.status == TurnStatus::Failed) {
        finish(event.status, Issue::Failed);
    } else if (event.status == TurnStatus::Interrupted) {
        finish(event.status, Issue::Interrupted);
    } else {
        finish(event.status);
    }
}

bool Turn::checkSize(qsizetype size)
{
    if (size <= MaxText)
        return true;
    finish(TurnStatus::Unconfirmed, Issue::TextLimit);
    return false;
}

Turn::Merge Turn::merge(Items &items, const TurnEvent &event, Mode mode)
{
    // Reject a conflicting snapshot as a whole, independently of its lifecycle status.
    const auto coverage = items.coverage(event);
    if (coverage == Items::Coverage::Conflict) {
        emit invalidMessage();
        return Merge::Applied;
    }
    const bool append = event.type == TurnEvent::Type::Delta;
    const bool snapshot = event.type == TurnEvent::Type::Snapshot;
    const bool partial = snapshot && coverage == Items::Coverage::Partial;
    for (const auto &incoming : event.items) {
        auto existing = items.entries.find(incoming.id);
        const bool known = existing != items.entries.end();
        if (!known && items.entries.size() >= MaxItems) {
            finish(TurnStatus::Unconfirmed, Issue::ItemLimit);
            return Merge::Stopped;
        }
        if (known && existing->info.status != ItemStatus::Running
            && (incoming.status == ItemStatus::Running || (snapshot && !event.terminal())))
            continue;
        if (known && !append && incoming.status == ItemStatus::Running && !existing->text.isEmpty())
            continue;
        const auto &text = incoming.text;
        const bool keepText = known && partial && text.isEmpty();
        const bool textChanged = incoming.kind == ItemKind::Agent && !keepText
            && (!known || (append ? !text.isEmpty() : text != existing->text));
        if (known && !textChanged && existing->info.status == incoming.status)
            continue;
        if (textChanged) {
            const auto growth = text.size() - (known && !append ? existing->text.size() : 0);
            if (mode == Mode::Live && !checkSize(items.textSize + growth))
                return Merge::Stopped;
            items.textSize += growth;
        }
        if (!known) {
            items.order.append(incoming.id);
            existing = items.entries.insert(incoming.id, Entry{});
            existing->info = {incoming.id, incoming.kind, incoming.status};
        }
        if (textChanged) {
            if (append) {
                existing->text += text;
            } else {
                existing->text = text;
                existing->replace = true;
            }
            existing->dirty = true;
        }
        existing->info.status = incoming.status;
        ++existing->info.revision;
        items.changed = true;
    }
    if (mode != Mode::FillGaps && coverage == Items::Coverage::Full && !event.items.isEmpty()) {
        items.applyOrder(event);
        return Merge::Ordered;
    }
    return Merge::Applied;
}

TurnIndex Turn::index(TurnStatus status)
{
    TurnIndex result{m_source, m_id, status, ++m_revision, {}};
    bool user = false;
    for (const auto &id : std::as_const(m_items.order)) {
        auto info = m_items.entries.constFind(id)->info;
        user |= info.kind == ItemKind::User;
        if (info.status == ItemStatus::Running && status != TurnStatus::InProgress
            && status != TurnStatus::Unconfirmed) {
            info.status = status == TurnStatus::Failed ? ItemStatus::Failed
                : status == TurnStatus::Interrupted ? ItemStatus::Interrupted : ItemStatus::Completed;
            ++info.revision;
        }
        result.items.append(info);
    }
    if (!user && !m_id.isEmpty())
        result.items.prepend({{}, ItemKind::User, ItemStatus::Completed, 1});
    return result;
}

void Turn::flush()
{
    if (!std::exchange(m_items.changed, false))
        return;
    TurnUpdate update{index(TurnStatus::InProgress), TurnUpdate::Kind::Streaming};
    for (const auto &id : std::as_const(m_items.order)) {
        auto &entry = m_items.entries[id];
        if (entry.info.kind != ItemKind::Agent)
            continue;
        if (m_items.reordered)
            update.replyOrder.append(id);
        if (!std::exchange(entry.dirty, false))
            continue;
        const bool append = !entry.replace && entry.published > 0;
        update.messages.append({id, append ? entry.text.sliced(entry.published) : entry.text, append});
        entry.published = entry.text.size();
        entry.replace = false;
    }
    m_items.reordered = false;
    emit updated(update);
}

void Turn::finish(TurnStatus status, Issue issue)
{
    // A status-only change can travel on the terminal event.
    if (m_items.reordered || std::any_of(m_items.entries.cbegin(), m_items.entries.cend(),
                                        [](const Entry &entry) { return entry.dirty; }))
        flush();
    const auto kind = status == TurnStatus::Unconfirmed ? TurnUpdate::Kind::Unconfirmed
                                                        : TurnUpdate::Kind::Finished;
    const TurnUpdate update{index(status), kind, {}, issue};
    m_items.changed = false;
    reset();
    m_uncertain = status == TurnStatus::Unconfirmed;
    emit updated(update);
}

void Turn::reset()
{
    flush();
    m_source = {};
    m_id.clear();
    m_revision = 0;
    m_uncertain = false;
    m_early.clear();
    m_earlyCount = m_earlySize = 0;
    m_items = {};
}

} // namespace relay
