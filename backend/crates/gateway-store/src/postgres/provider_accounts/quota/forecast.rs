//! 预测只读采样，在同一快照批量读取账号窗口的有界文档与累计用量

use gateway_admin::model::quota_forecast::QuotaForecastHistory;

use super::super::*;

pub(in crate::postgres::provider_accounts) async fn load_history(
    pool: &PgPool,
    budget: &crate::postgres::ObservabilityQueryBudget,
    windows: &[AccountUsageWindowQuery],
) -> AdminStoreResult<Vec<QuotaForecastHistory>> {
    let mut ranges = Vec::with_capacity(windows.len());
    for window in windows {
        validate_admin_account_ids(std::slice::from_ref(&window.account_id))
            .map_err(|error| admin_store_error(ENTITY, error))?;
        let range = ObservabilityRange::new(window.range.start, window.range.end)
            .map_err(|error| admin_store_error(ENTITY, error))?;
        if window.models.is_some() {
            return Err(AdminStoreError::new(
                AdminStoreErrorKind::Invalid,
                ENTITY,
                "quota forecast requires an account-wide window",
            ));
        }
        if range.end - range.start > TimeDelta::days(32) {
            return Err(AdminStoreError::new(
                AdminStoreErrorKind::Invalid,
                ENTITY,
                "forecast range exceeds supported quota windows",
            ));
        }
        ranges.push((window.account_id.as_str(), range));
    }
    if ranges.is_empty() {
        return Ok(Vec::new());
    }
    budget
        .run(
            pool,
            "load quota forecast history",
            |mut connection| async move {
                let mut snapshot =
                    crate::postgres::observability::AnalyticsSnapshot::new_for_accounts(
                        &mut connection,
                    )
                    .await?;
                let history = snapshot.forecast_histories(&ranges).await?;
                snapshot.finish().await?;
                Ok(history)
            },
        )
        .await
        .map_err(|error| admin_store_error(ENTITY, error))
}
