use std::time::Duration;

use crate::{
    db::dialogs::{self, MatchResult},
    error::AppError,
    state::AppState,
};

pub async fn join(state: &AppState, user_id: i64) -> Result<MatchResult, AppError> {
    let allowed = state
        .limiter
        .allow(
            "dialog_start",
            user_id,
            state.config.rate_limit_dialog_starts_per_minute,
            Duration::from_secs(60),
        )
        .await;
    if !allowed {
        return Err(AppError::RateLimited(
            "too many dialog searches; try again later".to_owned(),
        ));
    }
    dialogs::join_queue(&state.db, user_id).await
}

pub async fn stop(state: &AppState, user_id: i64) -> Result<(), AppError> {
    if let Some(session) = dialogs::active_for_user(&state.db, user_id).await? {
        dialogs::close(&state.db, session.id).await?;
    }
    dialogs::leave_queue(&state.db, user_id).await
}
