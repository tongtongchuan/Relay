use std::collections::HashSet;

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use super::Store;
use crate::core::errors::{CoreError, CoreResult};
use crate::core::history::HistorySnapshot;
use crate::core::model::{SessionScope, SessionSummary};
use crate::core::search::{
    FindPage, SEARCH_PAGE_SIZE, SearchAction, SearchCategory, SearchGroup, SearchPage,
    SearchRequest, SearchText, fold, title_match,
};

#[derive(Clone)]
pub(crate) struct SearchJob {
    pub thread_id: String,
    pub ticket: Vec<u8>,
}

impl Store {
    pub(crate) fn invalidate_search(&self, id: &str, title: Option<&str>) -> CoreResult<()> {
        self.conn.lock().execute(
            "UPDATE search_threads SET state='pending', ticket=randomblob(16), title=coalesce(?2,title)
             WHERE thread_id=?1", params![id, title],
        )?;
        Ok(())
    }

    // A catalog RPC can outlive a rename, rebuild or remove/restore cycle.
    // Only accept metadata for the registration observed before the RPC.
    pub(crate) fn search_tickets(
        &self,
        scope: SessionScope,
    ) -> CoreResult<std::collections::HashMap<String, Vec<u8>>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT thread_id,ticket FROM visible_sessions JOIN search_threads USING(thread_id)
             WHERE project_id IS ?1 AND missing=0",
        )?;
        Ok(stmt
            .query_map([scope.project_id()], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?)
    }

    pub(crate) fn observe_metadata<'a>(
        &self,
        rows: impl Iterator<Item = (&'a SessionSummary, &'a Vec<u8>)>,
    ) -> CoreResult<bool> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let mut changed = false;
        {
            let mut update = tx.prepare_cached(
                "UPDATE search_threads SET title=?2, updated_at=?3,
                 state=CASE WHEN updated_at IS NOT ?3 THEN 'pending' ELSE state END,
                 ticket=randomblob(16)
                 WHERE thread_id=?1 AND ticket=?4 AND (title<>?2 OR updated_at IS NOT ?3)",
            )?;
            for (row, ticket) in rows {
                if let Some(updated) = row.updated_at {
                    changed |= update.execute(params![
                        row.session.thread_id,
                        row.title,
                        updated,
                        ticket
                    ])? > 0;
                }
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    pub(crate) fn change_index(&self, action: SearchAction) -> CoreResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        match action {
            SearchAction::Rebuild => {
                // Drop only derived data. Avoid firing one FTS deletion per
                // fragment and keep recent titles usable during the rebuild.
                tx.execute_batch(
                    "DROP TABLE search_fts;
                     DROP TABLE search_fragments;
                     UPDATE search_threads SET state='pending', ticket=randomblob(16);
                     INSERT OR IGNORE INTO search_threads(thread_id)
                        SELECT thread_id FROM visible_sessions WHERE missing=0;",
                )?;
                tx.execute_batch(super::schema::FRAGMENTS)?;
            }
            SearchAction::Retry => {
                tx.execute(
                    "UPDATE search_threads SET state='pending', ticket=randomblob(16)
                            WHERE state='failed'",
                    [],
                )?;
            }
            SearchAction::Pause => super::set_setting(&tx, "search_paused", "1")?,
            SearchAction::Resume => super::delete_setting(&tx, "search_paused")?,
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn next_search_job(&self) -> CoreResult<Option<SearchJob>> {
        Ok(self.conn.lock().query_row(
            "SELECT t.thread_id, ticket FROM search_threads t JOIN visible_sessions s USING(thread_id)
             WHERE state='pending' AND missing=0 AND NOT EXISTS
                (SELECT 1 FROM settings WHERE key='search_paused')
             ORDER BY last_opened_at DESC, created_at DESC, t.thread_id LIMIT 1", [],
            |row| Ok(SearchJob { thread_id: row.get(0)?, ticket: row.get(1)? }),
        ).optional()?)
    }

    pub(crate) fn fail_search_job(&self, job: &SearchJob) -> CoreResult<()> {
        self.conn.lock().execute(
            "UPDATE search_threads SET state='failed' WHERE thread_id=?1 AND ticket=?2",
            params![job.thread_id, job.ticket],
        )?;
        Ok(())
    }

    pub(crate) fn index_history(
        &self,
        job: &SearchJob,
        history: &HistorySnapshot,
    ) -> CoreResult<()> {
        if history.thread_id != job.thread_id {
            return Err(CoreError::invalid_request("Mismatched conversation"));
        }
        // Parse Markdown and normalize outside the database lock.
        let fragments: Vec<_> = history
            .fragments()
            .into_iter()
            .map(|part| {
                let folded = fold(&part.display);
                (part, folded)
            })
            .collect();
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        if tx.execute(
            "UPDATE search_threads SET state='ready', title=?3
             WHERE thread_id=?1 AND ticket=?2 AND state='pending'
             AND thread_id IN (SELECT thread_id FROM visible_sessions WHERE missing=0)
             AND NOT EXISTS (SELECT 1 FROM settings WHERE key='search_paused')",
            params![job.thread_id, job.ticket, history.title],
        )? == 0
        {
            return Ok(());
        }
        tx.execute(
            "DELETE FROM search_fragments WHERE thread_id=?1 AND ordinal>=?2",
            params![job.thread_id, fragments.len() as i64],
        )?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT INTO search_fragments(thread_id, ordinal, turn_id, item_id, attachment_index, display, folded)
                 VALUES (?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(thread_id,ordinal) DO UPDATE SET turn_id=excluded.turn_id,
                   item_id=excluded.item_id, attachment_index=excluded.attachment_index,
                   display=excluded.display, folded=excluded.folded
                 WHERE turn_id<>excluded.turn_id OR item_id<>excluded.item_id
                   OR attachment_index IS NOT excluded.attachment_index
                   OR display<>excluded.display OR folded<>excluded.folded")?;
            for (i, (part, folded)) in fragments.iter().enumerate() {
                insert.execute(params![
                    job.thread_id,
                    i as i64,
                    part.turn_id,
                    part.item_id,
                    part.attachment_index.map(|n| n as i64),
                    part.display,
                    folded
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    // Use a separate WAL reader for potentially long substring scans. A page,
    // its visibility checks and all excerpts share one consistent snapshot.
    fn search_read<T>(&self, read: impl FnOnce(&Connection) -> CoreResult<T>) -> CoreResult<T> {
        let path = self.conn.lock().path().map(str::to_owned);
        if let Some(path) = path.filter(|path| !path.is_empty()) {
            let mut reader = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let tx = reader.transaction()?;
            return read(&tx);
        }
        read(&self.conn.lock())
    }

    pub(crate) fn search(&self, request: &SearchRequest) -> CoreResult<SearchPage> {
        let needle = fold(request.query.trim());
        self.search_read(|conn| search(conn, request, &needle))
    }

    // Local display text only. Use the same visible-session and ready-index
    // restrictions as search, even when a stale result is still on screen.
    pub(crate) fn local_messages(&self, thread_id: &str, offset: u32) -> CoreResult<Vec<String>> {
        self.search_read(|conn| {
            let mut statement = conn.prepare(
                "SELECT f.display FROM search_fragments f
                 JOIN visible_sessions s USING(thread_id)
                 JOIN search_threads t USING(thread_id)
                 WHERE f.thread_id=?1 AND s.missing=0 AND t.state='ready'
                 ORDER BY f.ordinal LIMIT ?2 OFFSET ?3",
            )?;
            Ok(statement
                .query_map(params![thread_id, SEARCH_PAGE_SIZE as i64, offset], |row| {
                    row.get(0)
                })?
                .collect::<Result<Vec<_>, _>>()?)
        })
    }

    pub(crate) fn indexed_hits(
        &self,
        id: &str,
        needle: &str,
        offset: usize,
    ) -> CoreResult<Option<FindPage>> {
        self.search_read(|conn| {
            let ready = conn
                .prepare(
                    "SELECT 1 FROM visible_sessions JOIN search_threads USING(thread_id)
                 WHERE thread_id=?1 AND missing=0 AND state='ready'",
                )?
                .exists([id])?;
            ready
                .then(|| hits(conn, id, needle, offset, false))
                .transpose()
        })
    }
}

fn hits(
    conn: &Connection,
    id: &str,
    needle: &str,
    offset: usize,
    preview: bool,
) -> CoreResult<FindPage> {
    let mut page = FindPage::default();
    let mut stmt = conn.prepare_cached(
        "SELECT turn_id,item_id,attachment_index,display,folded FROM search_fragments
         WHERE thread_id=?1 AND instr(folded,?2)>0 ORDER BY ordinal",
    )?;
    let mut rows = stmt.query(params![id, needle])?;
    while let Some(row) = rows.next()? {
        SearchText {
            turn_id: &row.get::<_, String>(0)?,
            item_id: &row.get::<_, String>(1)?,
            attachment_index: row.get::<_, Option<u32>>(2)?.map(|n| n as usize),
            display: &row.get::<_, String>(3)?,
            folded: &row.get::<_, String>(4)?,
        }
        .collect_hits(needle, offset, &mut page, preview);
        if preview && page.total > 1 {
            break;
        }
    }
    Ok(page)
}

const SCOPE: &str = "s.missing=0 AND (?1 OR s.archived_at IS NULL) AND (?2 OR s.project_id IS ?3)";

fn search(conn: &Connection, req: &SearchRequest, needle: &str) -> CoreResult<SearchPage> {
    use SearchCategory::*;
    let mut page = SearchPage {
        paused: conn
            .prepare("SELECT 1 FROM settings WHERE key='search_paused'")?
            .exists([])?,
        ..Default::default()
    };
    let mut ranked = Vec::new();
    let project = req.scope.and_then(|scope| scope.project_id());
    let any_owner = req.scope.is_none();
    if !needle.is_empty() && matches!(req.category, All | Projects) {
        let mut stmt = conn.prepare(
            "SELECT id, display_name FROM projects WHERE removed_at IS NULL AND (?1 OR id=?2)
             ORDER BY sort_order,id",
        )?;
        let mut rows = stmt.query(params![any_owner, project])?;
        while let Some(row) = rows.next()? {
            let title = row.get::<_, String>(1)?;
            if let Some(matched) = title_match(&title, needle) {
                ranked.push((
                    false,
                    SearchGroup {
                        project_id: Some(row.get(0)?),
                        thread_id: None,
                        archived: false,
                        title,
                        title_match: Some(matched),
                        first: None,
                        more_hits: false,
                    },
                ));
            }
        }
    }
    let search_body = !needle.is_empty() && matches!(req.category, All | Messages);
    // Materialize a bounded set for selective trigram queries. For common
    // terms or shorter literals, seek each scoped thread in display order,
    // stopping at two hits per group and one page plus a lookahead.
    let candidates = if search_body && needle.chars().nth(2).is_some() && !needle.contains('\0') {
        let phrase = format!("\"{}\"", needle.replace('"', "\"\""));
        let mut stmt = conn.prepare(
            "SELECT thread_id FROM search_fragments WHERE id IN
             (SELECT rowid FROM search_fts WHERE search_fts MATCH ?1 LIMIT 1024)",
        )?;
        let ids = stmt
            .query_map([phrase], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        (ids.len() < 1024).then(|| ids.into_iter().collect::<HashSet<_>>())
    } else {
        None
    };
    if req.category != Projects || needle.is_empty() {
        let mut stmt = conn.prepare(&format!(
            "SELECT s.thread_id,s.project_id,s.archived_at IS NOT NULL,t.title,t.state,s.last_opened_at
             FROM visible_sessions s JOIN search_threads t USING(thread_id) WHERE {SCOPE}
             ORDER BY CASE WHEN ?4 THEN s.last_opened_at END DESC,
                      coalesce(s.last_sent_at,s.created_at) DESC,s.thread_id"))?;
        let mut rows = stmt.query(params![
            req.include_archived,
            any_owner,
            project,
            needle.is_empty()
        ])?;
        while let Some(row) = rows.next()? {
            let state = row.get::<_, String>(4)?;
            match state.as_str() {
                "failed" => page.failed += 1,
                "pending" => page.pending += 1,
                _ => {}
            }
            let id = row.get::<_, String>(0)?;
            let title = row.get::<_, String>(3)?;
            let matched = if req.category == Messages {
                None
            } else {
                title_match(&title, needle)
            };
            let check = search_body
                && state == "ready"
                && candidates.as_ref().is_none_or(|ids| ids.contains(&id));
            if needle.is_empty() {
                if row.get::<_, Option<i64>>(5)?.is_none() {
                    continue;
                }
            } else if matched.is_none() && !check {
                continue;
            }
            ranked.push((
                check,
                SearchGroup {
                    project_id: row.get(1)?,
                    thread_id: Some(id),
                    archived: row.get(2)?,
                    title,
                    title_match: matched,
                    first: None,
                    more_hits: false,
                },
            ));
        }
    }
    ranked.sort_by_key(|(_, group)| group.thread_id.is_some() && group.title_match.is_none());
    let mut skip = req.offset;
    for (check, mut group) in ranked {
        if check && let Some(id) = &group.thread_id {
            let mut preview = hits(conn, id, needle, 0, true)?;
            group.first = preview.hits.pop();
            group.more_hits = preview.total > 1;
            if group.first.is_none() && group.title_match.is_none() {
                continue;
            }
        }
        if skip > 0 {
            skip -= 1;
        } else if page.groups.len() == SEARCH_PAGE_SIZE {
            page.has_more = true;
            break;
        } else {
            page.groups.push(group);
        }
    }
    Ok(page)
}

#[cfg(test)]
mod tests;
