use super::super::directories::{directory_available, is_same_path};
use super::super::errors::{CoreError, CoreResult, codes};
use super::super::model::{ConversationTarget, SessionLocation};
use crate::store::Store;

/// Reject any further redirection or loss of a resolved root before delivery.
pub(super) fn validate_location(location: &SessionLocation) -> CoreResult<()> {
    let cwd = location.checked_cwd()?;
    if location.available_roots.is_empty()
        || !location
            .available_roots
            .iter()
            .any(|root| is_same_path(root, cwd))
    {
        return Err(
            CoreError::new(codes::PROJECT_PATH_INVALID, "Primary folder is unavailable")
                .with_detail(location.cwd.clone()),
        );
    }
    if let Some(root) = location
        .available_roots
        .iter()
        .find(|root| !is_same_path(root, cwd) && !directory_available(root))
    {
        return Err(CoreError::new(
            codes::PROJECT_PATH_INVALID,
            "Working folder changed while preparing the request",
        )
        .with_detail(root));
    }
    Ok(())
}

fn latest_location(
    store: &Store,
    target: &ConversationTarget,
    current: &SessionLocation,
) -> CoreResult<SessionLocation> {
    let fresh = store.resolve_target(target)?.ok_or_else(|| {
        CoreError::new(codes::THREAD_NOT_READY, "Conversation folder unavailable")
    })?;
    if fresh.scope != current.scope || fresh.directory_id() != current.directory_id() {
        return Err(CoreError::new(
            codes::THREAD_NOT_READY,
            "The conversation folder changed. Reopen this conversation to continue.",
        ));
    }
    Ok(fresh)
}

/// A process initialized in another primary may have loaded a different policy.
pub(super) fn opening_location(
    store: &Store,
    target: &ConversationTarget,
    initial: &SessionLocation,
) -> CoreResult<SessionLocation> {
    let fresh = latest_location(store, target, initial)?;
    if !is_same_path(&initial.cwd, &fresh.cwd) {
        return Err(CoreError::new(
            codes::THREAD_NOT_READY,
            "The primary folder changed during initialization. Reopen the conversation.",
        ));
    }
    validate_location(&fresh)?;
    Ok(fresh)
}

pub(super) fn refresh_location(
    store: &Store,
    thread_id: &str,
    current: &SessionLocation,
    roots_acknowledged: bool,
) -> CoreResult<SessionLocation> {
    let fresh = latest_location(store, &ConversationTarget::session(thread_id), current)?;
    if !roots_acknowledged && fresh.available_roots.len() > 1 {
        return Err(multi_root_error(&fresh.available_roots, &[]));
    }
    Ok(fresh)
}

/// Codex 0.179.0 echoes the applied runtime workspace roots. A newer or older
/// server that ignores the experimental field must not continue with a
/// partially authorized project.
pub(super) fn ensure_response_roots(requested: &[String], response: &[String]) -> CoreResult<()> {
    if response.is_empty() {
        if requested.len() <= 1 {
            return Ok(());
        }
        return Err(multi_root_error(requested, response));
    }
    let matches = requested.len() == response.len()
        && requested
            .iter()
            .all(|expected| response.iter().any(|actual| is_same_path(expected, actual)));
    if matches {
        Ok(())
    } else if requested.len() > 1 {
        Err(multi_root_error(requested, response))
    } else {
        Err(CoreError::new(
            codes::CODEX_PROTOCOL_ERROR,
            "Codex did not apply the requested working folder",
        )
        .with_detail(format!("requested {requested:?}, got {response:?}")))
    }
}

fn multi_root_error(requested: &[String], response: &[String]) -> CoreError {
    CoreError::new(
        codes::PROJECT_MULTI_ROOT_UNSUPPORTED,
        "Codex did not apply every project folder. Update Codex or keep one folder.",
    )
    .with_detail(format!("requested {requested:?}, got {response:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_roots_must_match_the_requested_scope() {
        let multi = vec!["/a".to_string(), "/b".to_string()];
        assert!(ensure_response_roots(&multi, &multi).is_ok());
        assert_eq!(
            ensure_response_roots(&multi, &["/a".to_string()])
                .unwrap_err()
                .code,
            codes::PROJECT_MULTI_ROOT_UNSUPPORTED
        );
        assert_eq!(
            ensure_response_roots(&multi, &["/a".to_string(), "/c".to_string()])
                .unwrap_err()
                .code,
            codes::PROJECT_MULTI_ROOT_UNSUPPORTED
        );
        // Older/single-root servers may omit the response field, but a
        // mismatching response must still be rejected.
        assert!(ensure_response_roots(&["/a".to_string()], &[]).is_ok());
        assert_eq!(
            ensure_response_roots(&["/a".to_string()], &["/b".to_string()])
                .unwrap_err()
                .code,
            codes::CODEX_PROTOCOL_ERROR
        );
        assert_eq!(
            ensure_response_roots(&multi, &[]).unwrap_err().code,
            codes::PROJECT_MULTI_ROOT_UNSUPPORTED
        );
    }
}
