//! 账号预测按服务商批量读取本地额度，在同一历史快照内为各窗口配对采样

use super::*;
use crate::model::{
    accounts::AccountRecord,
    quota_forecast::{
        QuotaForecastHistory, QuotaForecastPoint, QuotaForecastSample, account_quota_forecasts,
        quota_forecast_source_window, select_forecast_sample,
    },
};
use chrono::{DateTime, TimeDelta};

struct Snapshot<'a> {
    account: &'a AccountRecord,
    provider: Arc<dyn ProviderAdmin>,
    quota: ProviderQuota,
}

pub(super) async fn load(
    service: &DefaultAccountsService,
    ids: &[ProviderAccountId],
) -> Result<Vec<Result<AccountQuotaForecastReport, AdminError>>, AdminError> {
    let records = service
        .accounts
        .load_account_records(ids)
        .await
        .map_err(|error| map_store_error(error, "forecast accounts"))?;
    let accounts = records
        .iter()
        .map(|record| (record.id.as_str(), record))
        .collect::<BTreeMap<_, _>>();
    let mut groups = BTreeMap::new();
    let mut snapshots = BTreeMap::new();
    for id in ids {
        let Some(&account) = accounts.get(id.as_str()) else {
            continue;
        };
        let provider = match service.providers.require(&account.provider_kind) {
            Ok(provider) => provider,
            Err(error) => {
                snapshots.insert(
                    id.as_str(),
                    Err(map_provider_error(error, "provider account")),
                );
                continue;
            }
        };
        if !provider
            .account_capabilities(id, &account.authentication_kind)
            .quota_forecast
        {
            snapshots.insert(
                id.as_str(),
                Err(AdminError::invalid("该账号不支持额度预测")),
            );
            continue;
        }
        let (_, requests) = groups
            .entry(&account.provider_kind)
            .or_insert_with(|| (provider, Vec::new()));
        requests.push(ProviderQuotaReadRequest {
            account,
            rolling_usage: None,
        });
    }
    for (provider, requests) in groups.into_values() {
        let quotas = super::super::peer_link::upstream::read_quotas(
            service.upstream_info.as_deref(),
            provider.as_ref(),
            &requests,
        )
        .await;
        if quotas.len() != requests.len() {
            for request in requests {
                snapshots.insert(
                    &request.account.id,
                    Err(AdminError::internal("缺少额度快照")),
                );
            }
            continue;
        }
        for (request, quota) in requests.into_iter().zip(quotas) {
            snapshots.insert(
                &request.account.id,
                quota
                    .map(|quota| Snapshot {
                        account: request.account,
                        provider: Arc::clone(&provider),
                        quota,
                    })
                    .map_err(|error| map_provider_error(error, "forecast quota snapshot")),
            );
        }
    }
    let snapshots = ids
        .iter()
        .map(|id| {
            snapshots
                .remove(id.as_str())
                .unwrap_or_else(|| Err(AdminError::not_found("服务商账号不存在")))
        })
        .collect::<Vec<_>>();
    let now = Utc::now();
    // 保持同一账号的周、月窗口共用快照，整页至多占用四个既有观测查询名额
    let batch_size = snapshots.len().div_ceil(4).max(5);
    let batches = snapshots
        .chunks(batch_size)
        .map(|batch| reports(service.accounts.as_ref(), batch, now));
    Ok(futures::future::join_all(batches)
        .await
        .into_iter()
        .flatten()
        .collect())
}

async fn reports(
    store: &dyn AccountStore,
    snapshots: &[Result<Snapshot<'_>, AdminError>],
    now: DateTime<Utc>,
) -> Vec<Result<AccountQuotaForecastReport, AdminError>> {
    let mut queries = Vec::new();
    let plans = snapshots
        .iter()
        .map(|snapshot| {
            let snapshot = snapshot.as_ref().map_err(Clone::clone)?;
            let windows = snapshot.windows(now)?;
            queries.extend(windows.iter().map(|window| window.query.clone()));
            Ok((snapshot, windows))
        })
        .collect::<Vec<Result<_, AdminError>>>();
    let mut histories = if queries.is_empty() {
        Ok(Vec::new())
    } else {
        store
            .load_quota_forecast_histories(&queries)
            .await
            .map_err(|error| map_store_error(error, "forecast paired usage"))
    }
    .and_then(|rows| {
        if rows.len() != queries.len() {
            return Err(AdminError::internal("额度预测窗口数量不匹配"));
        }
        Ok(rows.into_iter())
    });
    plans
        .into_iter()
        .map(|plan| {
            let (snapshot, windows) = plan?;
            let samples = if windows.is_empty() {
                Vec::new()
            } else {
                let rows = histories.as_mut().map_err(|error| error.clone())?;
                windows
                    .into_iter()
                    .zip(rows)
                    .map(|(window, history)| window.sample(snapshot, history))
                    .collect()
            };
            Ok(AccountQuotaForecastReport {
                account_id: snapshot.account.id.clone(),
                generated_at: now,
                forecasts: account_quota_forecasts(
                    &snapshot.quota,
                    snapshot.account.created_at,
                    now,
                    &samples,
                ),
            })
        })
        .collect()
}

struct Window<'a> {
    query: AccountUsageWindowQuery,
    window: &'a ProviderQuotaWindow,
    reset_at: DateTime<Utc>,
    window_duration: TimeDelta,
    percent: f64,
}

impl Snapshot<'_> {
    fn windows(&self, now: DateTime<Utc>) -> Result<Vec<Window<'_>>, AdminError> {
        let mut windows = Vec::new();
        let mut selected_keys = BTreeSet::new();
        for period in [AccountUsagePeriod::Weekly, AccountUsagePeriod::Monthly] {
            let Some((window, _)) = quota_forecast_source_window(&self.quota, period) else {
                continue;
            };
            // 缺少一个周期时两个结果会复用同一窗口，只查询一次历史快照
            if !selected_keys.insert(window.key.as_str()) {
                continue;
            }
            let (Some(mut query), Some(observed), Some(percent)) = (
                quota_usage_window(&self.account.id, window),
                self.quota.observed_at,
                window.used_percent,
            ) else {
                continue;
            };
            let reset_at = query.range.end;
            let window_duration = reset_at - query.range.start;
            query.range.start = query.range.start.max(self.account.created_at);
            if query.range.start >= observed
                || observed > now
                || now >= query.range.end
                || !percent.is_finite()
                || !(0.0..=100.0).contains(&percent)
            {
                continue;
            }
            query.range.end = observed;
            if observed - query.range.start > TimeDelta::days(32) {
                return Err(AdminError::invalid("额度预测窗口过长"));
            }
            windows.push(Window {
                query,
                window,
                reset_at,
                window_duration,
                percent,
            });
        }
        Ok(windows)
    }
}

impl Window<'_> {
    fn sample(self, snapshot: &Snapshot<'_>, history: QuotaForecastHistory) -> QuotaForecastSample {
        let Self {
            query,
            window,
            reset_at,
            window_duration,
            percent,
        } = self;
        let observed = query.range.end;
        let Snapshot {
            quota, provider, ..
        } = snapshot;
        let mut points = Vec::new();
        let mut plan_changed = false;
        for point in history.points {
            let Some(fact) =
                provider.quota_forecast_observation(&point.provider_observation, window)
            else {
                continue;
            };
            let (Some(current_plan), Some(previous_plan)) =
                (quota.plan_type.as_deref(), fact.plan_type.as_deref())
            else {
                continue;
            };
            let Some(start) = fact.reset_at.checked_sub_signed(window_duration) else {
                continue;
            };
            if point.completed_at >= observed
                || point.started_at < query.range.start
                || point.completed_at < start
                || point.completed_at >= fact.reset_at
            {
                continue;
            }
            if !current_plan.eq_ignore_ascii_case(previous_plan) {
                points.clear();
                plan_changed = true;
                continue;
            }
            points.push(QuotaForecastPoint {
                started_at: point.started_at,
                observed_at: point.completed_at,
                reset_at: fact.reset_at,
                used_percent: fact.used_percent,
                usage: point.usage,
            });
        }
        select_forecast_sample(
            window.key.clone(),
            query.range.start,
            QuotaForecastPoint {
                started_at: observed,
                observed_at: observed,
                reset_at,
                used_percent: percent,
                usage: history.usage,
            },
            points,
            history.pending_request_count,
            plan_changed,
        )
    }
}
