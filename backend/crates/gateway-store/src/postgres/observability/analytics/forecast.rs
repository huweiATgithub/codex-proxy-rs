//! 预测累计使用开始时间与完成时间的二维汇总，采样边界及待投影版本读取精确事实

use super::*;
use gateway_admin::model::provider_credentials::ProviderDocument;
use gateway_admin::model::quota_forecast::{
    MAX_FORECAST_HISTORY_POINTS, QuotaForecastHistory, QuotaForecastHistoryPoint,
    QuotaForecastUsage,
};
use gateway_core::account::OpaqueProviderData;
use sqlx::postgres::PgRow;

pub(super) const COLLECTION: &str = "account_completion";
const COMPLETION_SECONDS: i64 = 300;
const USES_QUOTA_CREDITS: &str =
    "coalesce(mr.provider_observation_json->'quotaCreditsUsed'='true'::jsonb,false)";
const COUNTERS: [&str; 10] = [
    "request_count",
    "completed_request_count",
    "window_total_tokens",
    "input_tokens",
    "output_tokens",
    "cached_input_tokens",
    "missing_token_count",
    "known_cost_count",
    "unavailable_cost_count",
    "excluded_request_count",
];

pub(super) fn dimensions(row: &PgRow) -> StoreResult<Vec<String>> {
    let completed: Option<DateTime<Utc>> = get(row, "completed_at")?;
    let terminal = get::<String>(row, "outcome")? != "running";
    Ok(vec![
        get::<Option<String>>(row, "provider_account_ref")?.unwrap_or_default(),
        completed
            .filter(|_| terminal)
            .map(|time| time.timestamp().div_euclid(COMPLETION_SECONDS).to_string())
            .unwrap_or_default(),
    ])
}

pub(super) fn state(row: &PgRow) -> StoreResult<MetricState> {
    let mut state = MetricState::default();
    state.increment("request_count", 1)?;
    state.add_cost("USD", "0")?;
    if get::<Option<DateTime<Utc>>>(row, "completed_at")?.is_none()
        || get::<String>(row, "outcome")? == "running"
    {
        return Ok(state);
    }
    if !get::<bool>(row, "is_completed_usage")? {
        state.increment("excluded_request_count", 1)?;
        return Ok(state);
    }
    state.increment("completed_request_count", 1)?;
    let input = optional_unsigned(row, "input_tokens")?;
    let output = optional_unsigned(row, "output_tokens")?;
    let total = optional_unsigned(row, "total_tokens")?;
    state.increment(
        "window_total_tokens",
        total.unwrap_or(
            input
                .unwrap_or_default()
                .checked_add(output.unwrap_or_default())
                .ok_or_else(|| invalid("forecast token overflow"))?,
        ),
    )?;
    state.increment("input_tokens", input.unwrap_or_default())?;
    state.increment("output_tokens", output.unwrap_or_default())?;
    state.increment(
        "cached_input_tokens",
        optional_unsigned(row, "cached_input_tokens")?.unwrap_or_default(),
    )?;
    state.increment(
        "missing_token_count",
        u64::from(total.is_none() && (input.is_none() || output.is_none())),
    )?;
    let source: String = get(row, "cost_source")?;
    let amount: Option<String> = get(row, "cost_amount_text")?;
    let known = matches!(source.as_str(), "calculated" | "provider_reported")
        && get::<Option<String>>(row, "cost_currency")?.as_deref() == Some("USD")
        && amount.is_some();
    state.increment("known_cost_count", u64::from(known))?;
    state.increment("unavailable_cost_count", u64::from(!known))?;
    if known {
        state.add_cost(
            "USD",
            amount
                .as_deref()
                .ok_or_else(|| invalid("missing forecast amount"))?,
        )?;
    }
    Ok(state)
}

// 同一账号可有不同周期和采样点，按输入窗口序号归并，保留没有观测或用量的窗口
struct ForecastWindow<'a> {
    account: &'a str,
    range: ObservabilityRange,
    documents: Vec<PgRow>,
    cutoffs: Vec<DateTime<Utc>>,
    quarters: Option<&'a [DateTime<Utc>]>,
    states: Vec<MetricState>,
}

impl ForecastWindow<'_> {
    fn boundaries(&self) -> Vec<i64> {
        let mut boundaries = self
            .cutoffs
            .iter()
            .map(|time| time.timestamp().div_euclid(COMPLETION_SECONDS))
            .collect::<Vec<_>>();
        boundaries.dedup();
        boundaries
    }

    // 完整桶之间的空隙包含首尾不足一刻钟的部分和待重建的桶，按连续区间回读
    fn uncovered(&self) -> (Vec<DateTime<Utc>>, Vec<DateTime<Utc>>) {
        let mut starts = Vec::new();
        let mut ends = Vec::new();
        let mut cursor = self.range.start;
        for &quarter in self.quarters.unwrap_or_default() {
            if cursor < quarter {
                starts.push(cursor);
                ends.push(quarter);
            }
            cursor = quarter + TimeDelta::minutes(15);
        }
        if cursor < self.range.end {
            starts.push(cursor);
            ends.push(self.range.end);
        }
        (starts, ends)
    }

    fn history(self) -> StoreResult<QuotaForecastHistory> {
        let Self {
            states,
            documents,
            cutoffs,
            ..
        } = self;
        let pending_request_count = states
            .last()
            .map_or(0, |state| state.count("request_count"));
        let mut cumulative = MetricState::default();
        let mut usages = Vec::with_capacity(cutoffs.len());
        for state in states.iter().take(cutoffs.len()) {
            cumulative.merge(state)?;
            usages.push(usage(&cumulative)?);
        }
        let mut points = Vec::with_capacity(documents.len());
        for (row, usage) in documents.into_iter().zip(&usages) {
            let document: sqlx::types::Json<serde_json::Map<String, serde_json::Value>> =
                get(&row, "document")?;
            points.push(QuotaForecastHistoryPoint {
                started_at: get(&row, "started_at")?,
                completed_at: get(&row, "completed_at")?,
                usage: usage.clone(),
                provider_observation: ProviderDocument::new(OpaqueProviderData::new(document.0)),
            });
        }
        Ok(QuotaForecastHistory {
            points,
            usage: usage(&cumulative)?,
            pending_request_count,
        })
    }
}

impl AnalyticsSnapshot<'_> {
    pub(crate) async fn forecast_histories(
        &mut self,
        ranges: &[(&str, ObservabilityRange)],
    ) -> StoreResult<Vec<QuotaForecastHistory>> {
        let mut documents = (0..ranges.len()).map(|_| Vec::new()).collect::<Vec<_>>();
        let mut query = QueryBuilder::<Postgres>::new("with requested(idx,account,lo,hi) as (");
        query.push_values(
            ranges.iter().enumerate(),
            |mut row, (index, &(account, range))| {
                row.push_bind(index as i32)
                    .push_bind(account)
                    .push_bind(range.start)
                    .push_bind(range.end);
            },
        );
        query
            .push("), samples(n) as (select ")
            .push_bind(MAX_FORECAST_HISTORY_POINTS as i32)
            .push(") ")
            .push(DOCUMENTS);
        let rows = query
            .build()
            .fetch_all(&mut *self.tx)
            .await
            .map_err(|error| postgres_unavailable("sample forecast documents", error))?;
        for row in rows {
            window_mut(&mut documents, &row)?.push(row);
        }

        // 本页各当前周期只选一次完整桶，首尾边界按每个账号实际观测时刻裁剪
        let projected = ranges
            .iter()
            .map(|(_, range)| *range)
            .filter(|range| self.projection_covers(*range))
            .reduce(|a, b| ObservabilityRange {
                start: a.start.min(b.start),
                end: a.end.max(b.end),
            });
        let quarters = if let Some(range) = projected {
            self.summary_buckets(range, false).await?.1
        } else {
            Vec::new()
        };
        let mut windows = Vec::with_capacity(ranges.len());
        for (&(account, range), documents) in ranges.iter().zip(documents) {
            let mut cutoffs = documents
                .iter()
                .map(|row| get(row, "completed_at"))
                .collect::<StoreResult<Vec<DateTime<Utc>>>>()?;
            if cutoffs.last() != Some(&range.end) {
                cutoffs.push(range.end);
            }
            let quarters = self.projection_covers(range).then(|| {
                let from = quarters.partition_point(|&q| q < range.start);
                let remaining = &quarters[from..];
                let len = remaining.partition_point(|&q| q + TimeDelta::minutes(15) <= range.end);
                &remaining[..len]
            });
            windows.push(ForecastWindow {
                account,
                range,
                documents,
                quarters,
                states: vec![MetricState::default(); cutoffs.len() + 1],
                cutoffs,
            });
        }

        self.forecast_facts(&mut windows, FactSelection::Source)
            .await?;
        if projected.is_some() {
            self.forecast_summaries(&mut windows).await?;
            self.forecast_facts(&mut windows, FactSelection::CompletionEdges)
                .await?;
            self.forecast_facts(&mut windows, FactSelection::Projected)
                .await?;
            if let Some(pending) = self.forecast_pending().await? {
                self.forecast_facts(&mut windows, FactSelection::Previous(pending))
                    .await?;
                self.forecast_facts(&mut windows, FactSelection::Current(pending))
                    .await?;
            }
            // 汇总包含全部交付，待投影版本补齐后再移除点数请求的贡献
            self.forecast_facts(&mut windows, FactSelection::Credits)
                .await?;
        }
        windows.into_iter().map(ForecastWindow::history).collect()
    }

    async fn forecast_pending(&mut self) -> StoreResult<Option<Pending>> {
        if self.status.oldest_pending_at.is_none() {
            return Ok(None);
        }
        // 只探测队列规模选择连接方式，统计信息可能滞后。两种路径都修正全部待投影版本
        const SMALL_QUEUE: i64 = 256;
        let count: i64 = sqlx::query_scalar(
            "select count(*) from (select from request_analytics_pending_requests limit $1) p",
        )
        .bind(SMALL_QUEUE + 1)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(|error| postgres_unavailable("check pending forecast requests", error))?;
        Ok(match count {
            0 => None,
            1..=SMALL_QUEUE => Some(Pending::Small),
            _ => Some(Pending::Backlog),
        })
    }

    async fn forecast_summaries(&mut self, windows: &mut [ForecastWindow<'_>]) -> StoreResult<()> {
        let Some(mut query) = window_query(windows, FactSelection::CompletionEdges) else {
            return Ok(());
        };
        let sums = COUNTERS
            .iter()
            .map(|name| format!("'{name}',coalesce(sum((counts->>'{name}')::numeric),0)"))
            .collect::<Vec<_>>()
            .join(",");
        // 每个窗口先聚合再返回，避免整页宽汇总一起排序并写入临时文件
        query.push(format!(
            " select w.idx,result.* from requested w cross join lateral (with selected as (select counts,costs,case when dimensions[2]='' then cardinality(w.cutoffs) else width_bucket(to_timestamp((dimensions[2]::bigint+1)*{COMPLETION_SECONDS})-interval '1 microsecond',w.cutoffs) end as slot
             from request_analytics_15m where dimensions[1]=w.account and bucket_start=any(w.quarters)
             and collection='{COLLECTION}' and schema_version={SCHEMA_VERSION} and histogram_version={HISTOGRAM_VERSION}
             and (dimensions[2]='' or not(nullif(dimensions[2],'')::bigint=any(w.boundaries))))
             select slot,jsonb_build_object({sums}) as counts,jsonb_build_object('USD',coalesce(sum((costs->>'USD')::numeric),0)::text) as costs,'{{}}'::jsonb as distributions,null::timestamptz as last_used_at from selected group by slot) result"
        ));
        let rows = query
            .build()
            .fetch_all(&mut *self.tx)
            .await
            .map_err(|error| postgres_unavailable("read forecast completion summaries", error))?;
        merge_rows(windows, rows, ForecastMerge::Add)
    }

    async fn forecast_facts(
        &mut self,
        windows: &mut [ForecastWindow<'_>],
        selection: FactSelection,
    ) -> StoreResult<()> {
        let Some(mut query) = window_query(windows, selection) else {
            return Ok(());
        };
        let table = match selection {
            FactSelection::Source | FactSelection::Current(_) => "model_requests",
            FactSelection::Credits => "credit_candidates",
            _ => "request_analytics_facts",
        };
        query.push(", matching as (select w.idx,mr.*,case when mr.completed_at is not null and mr.outcome <> 'running' then width_bucket(mr.completed_at-interval '1 microsecond',w.cutoffs) else cardinality(w.cutoffs) end as slot,coalesce((")
            .push(completed_usage_fact_predicate("mr"))
            .push("),false) and mr.completed_at is not null and mr.outcome <> 'running'");
        if matches!(selection, FactSelection::Source) {
            query.push(" and not ").push(USES_QUOTA_CREDITS);
        }
        query.push(" as included from requested w ");
        match selection {
            FactSelection::CompletionEdges => {
                // 保留按完成时间小桶的参数化索引扫描，避免展开后扫描整段账号事实再逐桶匹配
                // OFFSET 0 不裁剪数据，只阻止此相关子查询被合并到外层连接
                query.push(format!("cross join lateral unnest(w.boundaries) edge(bucket)
                    cross join lateral (select * from {table} f where f.provider_account_ref=w.account and f.completed_at >= to_timestamp(edge.bucket*{COMPLETION_SECONDS}) and f.completed_at < to_timestamp((edge.bucket+1)*{COMPLETION_SECONDS}) and f.outcome <> 'running' offset 0) mr
                    where mr.started_at >= w.lo and mr.started_at < w.hi and date_bin(interval '15 minutes',mr.started_at,timestamptz '2000-01-01 UTC')=any(w.quarters)"));
            }
            FactSelection::Projected => {
                query.push(format!("cross join lateral unnest(w.starts,w.ends) span(lo,hi)
                    cross join lateral (select * from {table} f where f.provider_account_ref=w.account and f.started_at >= span.lo and f.started_at < span.hi offset 0) mr"));
            }
            _ => {
                query.push(format!("join {table} mr on mr.provider_account_ref=w.account and mr.started_at >= w.lo and mr.started_at < w.hi"));
                if matches!(
                    selection,
                    FactSelection::Previous(Pending::Small)
                        | FactSelection::Current(Pending::Small)
                ) {
                    query.push(" where mr.id=any(array(select request_id from request_analytics_pending_requests))");
                } else if matches!(selection, FactSelection::Credits) {
                    query.push(" where mr.outcome='succeeded' and mr.provider_observation_json is not null and mr.completed_at <@ tstzrange(w.lo,w.hi,'[]') and ").push(USES_QUOTA_CREDITS);
                }
            }
        }
        // 多个累计指标复用同一分类结果，避免展开后重复判断完成用量并携带宽事实排序
        // OFFSET 0 保留全部行，只让分类在聚合前计算一次
        query.push("), classified as (select *,coalesce(cost_source in ('calculated','provider_reported') and cost_amount is not null and cost_currency='USD',false) as known_cost from matching offset 0)
            select idx,slot,jsonb_build_object(
                'request_count',count(*),
                'completed_request_count',count(*) filter(where included),
                'window_total_tokens',coalesce(sum(coalesce(total_tokens,coalesce(input_tokens,0)+coalesce(output_tokens,0))) filter(where included),0),
                'input_tokens',coalesce(sum(input_tokens) filter(where included),0),
                'output_tokens',coalesce(sum(output_tokens) filter(where included),0),
                'cached_input_tokens',coalesce(sum(cached_input_tokens) filter(where included),0),
                'missing_token_count',count(*) filter(where included and total_tokens is null and (input_tokens is null or output_tokens is null)),
                'known_cost_count',count(*) filter(where included and known_cost),
                'unavailable_cost_count',count(*) filter(where included and not known_cost),
                'excluded_request_count',count(*) filter(where not included and completed_at is not null and outcome <> 'running')) as counts,
                jsonb_build_object('USD',coalesce(sum(cost_amount) filter(where included and known_cost),0)::text) as costs,
                '{}'::jsonb as distributions,null::timestamptz as last_used_at from classified");
        if matches!(selection, FactSelection::Credits) {
            query.push(" where included");
        } else if matches!(
            selection,
            FactSelection::Previous(Pending::Backlog) | FactSelection::Current(Pending::Backlog)
        ) {
            // 先限定本批窗口，避免队列统计滞后时由队列驱动全量逐行回查
            query.push(" where exists(select from request_analytics_pending_requests p where p.request_id=classified.id) is true");
        }
        query.push(" group by idx,slot");
        let rows = query
            .build()
            .fetch_all(&mut *self.tx)
            .await
            .map_err(|error| postgres_unavailable("read exact forecast boundaries", error))?;
        let operation = match selection {
            FactSelection::Previous(_) => ForecastMerge::Subtract,
            FactSelection::Credits => ForecastMerge::ExcludeCredits,
            _ => ForecastMerge::Add,
        };
        merge_rows(windows, rows, operation)
    }
}

#[derive(Clone, Copy)]
enum Pending {
    Small,
    Backlog,
}

#[derive(Clone, Copy)]
enum FactSelection {
    Source,
    Credits,
    Projected,
    Previous(Pending),
    Current(Pending),
    CompletionEdges,
}

fn window_query(
    windows: &[ForecastWindow<'_>],
    selection: FactSelection,
) -> Option<QueryBuilder<Postgres>> {
    let mut selected = windows
        .iter()
        .enumerate()
        .filter(|(_, window)| match selection {
            FactSelection::Source => window.quarters.is_none(),
            FactSelection::CompletionEdges => {
                window.quarters.is_some_and(|quarters| !quarters.is_empty())
            }
            _ => window.quarters.is_some(),
        })
        .peekable();
    selected.peek()?;
    let mut query = QueryBuilder::<Postgres>::new("with requested(idx,account,lo,hi,cutoffs");
    match selection {
        FactSelection::CompletionEdges => query.push(",quarters,boundaries"),
        FactSelection::Projected => query.push(",starts,ends"),
        _ => &mut query,
    };
    query.push(") as (");
    query.push_values(selected.clone(), |mut row, (index, window)| {
        row.push_bind(index as i32)
            .push_bind(window.account)
            .push_bind(window.range.start)
            .push_bind(window.range.end)
            .push_bind(&window.cutoffs);
        match selection {
            FactSelection::CompletionEdges => {
                row.push_bind(window.quarters)
                    .push_bind(window.boundaries());
            }
            FactSelection::Projected => {
                let (starts, ends) = window.uncovered();
                row.push_bind(starts).push_bind(ends);
            }
            _ => {}
        }
    });
    query.push(")");
    if matches!(selection, FactSelection::Credits) {
        // 先合并各窗口的索引命中，避免逐账号随机回表，重叠窗口仍由外层连接分别计数
        // OFFSET 0 阻止点数标记判断下推到窗口筛选之前，避免读取全表的宽 JSON
        query.push(", credit_candidates as (select * from model_requests where ");
        for (i, (_, window)) in selected.enumerate() {
            if i > 0 {
                query.push(" or ");
            }
            query
                .push("(provider_account_ref=")
                .push_bind(window.account)
                .push(" and started_at >= ")
                .push_bind(window.range.start)
                .push(" and started_at < ")
                .push_bind(window.range.end)
                .push(")");
        }
        query.push(" offset 0)");
    }
    Some(query)
}

fn window_mut<'a, T>(windows: &'a mut [T], row: &PgRow) -> StoreResult<&'a mut T> {
    let index = usize::try_from(get::<i32>(row, "idx")?)
        .map_err(|_| invalid("negative forecast window"))?;
    windows
        .get_mut(index)
        .ok_or_else(|| invalid("forecast window out of range"))
}

#[derive(Clone, Copy)]
enum ForecastMerge {
    Add,
    Subtract,
    ExcludeCredits,
}

fn merge_rows(
    windows: &mut [ForecastWindow<'_>],
    rows: Vec<PgRow>,
    operation: ForecastMerge,
) -> StoreResult<()> {
    for row in rows {
        let index = usize::try_from(get::<i32>(&row, "slot")?)
            .map_err(|_| invalid("negative forecast slot"))?;
        let target = window_mut(windows, &row)?
            .states
            .get_mut(index)
            .ok_or_else(|| invalid("forecast slot out of range"))?;
        let state = MetricState::decode(&row)?;
        match operation {
            ForecastMerge::Add => target.merge(&state)?,
            ForecastMerge::Subtract | ForecastMerge::ExcludeCredits => {
                incremental::subtract(target, &state, &MetricState::default())?;
                if matches!(operation, ForecastMerge::ExcludeCredits) {
                    let count = state.count("completed_request_count");
                    target.increment("request_count", count)?;
                    target.increment("excluded_request_count", count)?;
                }
            }
        }
    }
    Ok(())
}

fn usage(state: &MetricState) -> StoreResult<QuotaForecastUsage> {
    Ok(QuotaForecastUsage {
        request_count: state.count("completed_request_count"),
        tokens: state.count("window_total_tokens"),
        input_tokens: state.count("input_tokens"),
        output_tokens: state.count("output_tokens"),
        cached_input_tokens: state.count("cached_input_tokens"),
        missing_token_count: state.count("missing_token_count"),
        known_cost_count: state.count("known_cost_count"),
        unavailable_cost_count: state.count("unavailable_cost_count"),
        excluded_request_count: state.count("excluded_request_count"),
        usd: state
            .costs
            .get("USD")
            .map(|value| {
                value
                    .parse::<f64>()
                    .map_err(|_| invalid("invalid forecast dollars"))
            })
            .transpose()?
            .unwrap_or_default(),
    })
}

// 按账号与完成时间索引定位每槽最后一份文档，开始时间仅作区间过滤，避免每槽重扫整窗
// 微秒边界向上取整，最后一槽包含观测时刻
const DOCUMENTS: &str = "select w.idx,mr.started_at,mr.completed_at,mr.provider_observation_json as document
    from requested w cross join samples cross join lateral generate_series(0,n-1) b(bucket) cross join lateral (
        select mr.started_at,mr.completed_at,mr.provider_observation_json
        from model_requests mr where mr.provider_account_ref=w.account and mr.started_at <@ tstzrange(w.lo,w.hi,'[)')
          and mr.completed_at >= w.lo + ceil(b.bucket*greatest(1,extract(epoch from (w.hi-w.lo))/n)*1000000)::bigint*interval '1 microsecond'
          and mr.completed_at < case when b.bucket=n-1 then w.hi+interval '1 microsecond' else least(w.hi+interval '1 microsecond',w.lo+ceil((b.bucket+1)*greatest(1,extract(epoch from (w.hi-w.lo))/n)*1000000)::bigint*interval '1 microsecond') end
          and mr.outcome <> 'running' and mr.provider_observation_json is not null
        order by mr.completed_at desc,mr.id desc limit 1
    ) mr order by w.idx,mr.completed_at";
