import type { InjectionKey, Ref } from 'vue'
import type { Account, AccountPersonalInfoResponse, AccountQuotaForecastResponse } from '@/api'
import { inject, onScopeDispose, provide, shallowReactive, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { getAccountPersonalInfo, getAccountQuotaForecasts } from '@/api'
import { ApiError } from '@/api/request'
import { notification as ZNotification } from '@/plugins/notification'
import { isRecord } from '@/utils/data'
import { errorMessage } from '@/utils/operation'

export type AccountInsightIdentity = Pick<Account, 'id'> & Partial<Pick<Account, 'provider' | 'resourceRef' | 'accountId' | 'userId' | 'authenticationKind' | 'insights' | 'capabilities'>>

interface PersonalInfoState {
  identity: string
  info: AccountPersonalInfoResponse | null
  loading: boolean
  error: string
}

type ForecastState
  = | { key: string, request: { controller: AbortController, keys: Map<string, string>, promise: Promise<void> } }
    | { key: string, report: AccountQuotaForecastResponse, expiresAt: number }
    | { key: string, error: string }

// 只在回读时检查，避免历史补录或费用重算后长期复用，不增加定时请求
const forecastCacheMs = 60_000

const insightsKey: InjectionKey<ReturnType<typeof createAccountInsights>> = Symbol('account-insights')

export function accountInsightKey(account: AccountInsightIdentity) {
  return JSON.stringify([
    account.id,
    account.provider,
    account.resourceRef,
    account.accountId,
    account.userId,
    account.authenticationKind,
  ])
}

function quotaRefreshMicros(account: Account) {
  // 刷新响应可带纳秒，列表从 PostgreSQL 回读同一快照时只保留微秒
  const value = account.quota.refreshedAt
  if (!value)
    return 0
  const micros = value.match(/\.\d{3}(\d{1,3})/)?.[1]
  return Date.parse(value) * 1000 + Number(micros?.padEnd(3, '0') ?? 0)
}

export function isCurrentQuotaUpdate(current: Account, updated: Account) {
  return current.addedAt === updated.addedAt
    && accountInsightKey(current) === accountInsightKey(updated)
    && quotaRefreshMicros(current) <= quotaRefreshMicros(updated)
}

function forecastKey(account: Account, now: number) {
  const { quota, usage } = account
  return JSON.stringify([
    accountInsightKey(account),
    account.addedAt,
    account.planType,
    quotaRefreshMicros(account),
    quota.windows.map(window => [
      window.key,
      window.group,
      window.accountWide,
      window.windowSeconds,
      window.usedPercent,
      window.resetAt,
      window.resetAt && Date.parse(window.resetAt) <= now,
      isRecord(window.localUsage) && [window.localUsage.requestCount, window.localUsage.totalTokens],
    ]),
    usage.requestCount,
    usage.totalTokens,
    usage.lastUsedAt,
    usage.knownCostCount,
    usage.costs.map(cost => [cost.currency, cost.estimatedAmount]),
  ])
}

function createAccountInsights(accounts: Ref<Account[]>, showUsage: () => boolean) {
  const { t } = useI18n({ useScope: 'global' })
  // 每个账号仅保留当前身份的读取结果，筛选、翻页和普通更新时间不使快照失效
  const personalStates = new Map<string, PersonalInfoState>()
  const personalRequests = new Map<string, { controller: AbortController, promise: Promise<boolean> }>()
  const forecasts = shallowReactive(new Map<string, ForecastState>())

  function personalInfo(account: AccountInsightIdentity) {
    const identity = accountInsightKey(account)
    let state = personalStates.get(account.id)
    if (!state || state.identity !== identity) {
      personalRequests.get(account.id)?.controller.abort()
      personalRequests.delete(account.id)
      state = shallowReactive<PersonalInfoState>({
        identity,
        info: null,
        loading: false,
        error: '',
      })
      personalStates.set(account.id, state)
    }
    const saved = account.insights?.subscription
    if (saved && Date.parse(saved.observedAt) > (Date.parse(state.info?.subscriptionObservedAt ?? '') || 0)) {
      state.info = {
        profile: null,
        profileError: null,
        ...state.info,
        subscription: saved.value,
        subscriptionObservedAt: saved.observedAt,
      }
    }
    return state
  }

  function loadPersonalInfo(account: AccountInsightIdentity) {
    const state = personalInfo(account)
    const pending = personalRequests.get(account.id)
    if (pending)
      return pending.promise
    const controller = new AbortController()
    state.loading = true
    state.error = ''
    const promise = getAccountPersonalInfo({ accountId: account.id }, { signal: controller.signal })
      .then((result) => {
        if (controller.signal.aborted)
          return false
        const previous = state.info
        const keepSubscription = (Date.parse(previous?.subscriptionObservedAt ?? '') || 0) > (Date.parse(result.subscriptionObservedAt ?? '') || 0)
        // 订阅 null 表示未知；个人统计明确失败时保留上次成功的统计
        state.info = {
          ...result,
          profile: result.profile ?? (result.profileError
            ? state.info?.profile ?? null
            : null),
          subscription: keepSubscription
            ? previous?.subscription ?? null
            : result.subscription,
          subscriptionObservedAt: keepSubscription
            ? previous?.subscriptionObservedAt ?? null
            : result.subscriptionObservedAt,
        }
        if (account.capabilities?.profile && (result.profileError || result.profile?.hasStatsError)) {
          ZNotification.error({ message: result.profileError || t('accounts.profile.statisticsUnavailable') })
        }
        return true
      })
      .catch((cause: unknown) => {
        if (!controller.signal.aborted && !(cause instanceof ApiError && cause.kind === 'cancelled'))
          state.error = errorMessage(cause)
        return false
      })
      .finally(() => {
        state.loading = false
        if (personalRequests.get(account.id)?.controller === controller)
          personalRequests.delete(account.id)
      })
    personalRequests.set(account.id, { controller, promise })
    return promise
  }

  function forecast(account: Account) {
    const state = forecasts.get(account.id)
    return {
      report: state && 'report' in state
        ? state.report
        : null,
      loading: !!state && 'request' in state,
      error: state && 'error' in state
        ? state.error
        : '',
    }
  }

  function invalidateForecast(id: string) {
    const state = forecasts.get(id)
    forecasts.delete(id)
    // 换绑、刷新或离页后，旧响应只能回填仍在等待它的行
    if (state && 'request' in state) {
      state.request.keys.delete(id)
      if (!state.request.keys.size)
        state.request.controller.abort()
    }
  }

  function loadForecasts(rows: Account[]) {
    const now = Date.now()
    const keys = new Map<string, string>()
    for (const account of rows) {
      const key = forecastKey(account, now)
      const state = forecasts.get(account.id)
      if (state?.key === key && ('request' in state || ('report' in state && state.expiresAt > now)))
        continue
      invalidateForecast(account.id)
      keys.set(account.id, key)
    }
    if (!keys.size)
      return

    const controller = new AbortController()
    const accountIds = Array.from(keys.keys())
    const promise = getAccountQuotaForecasts({ accountIds }, { signal: controller.signal, silent: true })
      .then((results) => {
        const byId = new Map(results.map(item => [item.accountId, item]))
        for (const [id, key] of keys) {
          const item = byId.get(id)
          forecasts.set(id, item && 'report' in item
            ? { key, report: item.report, expiresAt: Date.now() + forecastCacheMs }
            : { key, error: item?.error ?? t('common.errors.request') })
        }
      })
      .catch((cause: unknown) => {
        for (const [id, key] of keys) {
          if (cause instanceof ApiError && cause.kind === 'cancelled') {
            forecasts.delete(id)
          }
          else {
            forecasts.set(id, {
              key,
              error: errorMessage(cause),
            })
          }
        }
      })
    const request = { controller, keys, promise }
    for (const [id, key] of keys)
      forecasts.set(id, { key, request })
  }

  async function loadForecast(id: string) {
    const account = accounts.value.find(row => row.id === id)
    if (!account?.capabilities.quotaForecast)
      return false
    loadForecasts([account])
    const state = forecasts.get(id)
    if (state && 'request' in state)
      await state.request.promise
    const result = forecasts.get(id)
    return !!result && result.key === state?.key && 'report' in result
  }

  watch([accounts, showUsage], ([rows, visible]) => {
    // 排序与筛选会在请求期间短暂清空列表，等新页到达后再取消离页行
    if (!rows.length)
      return
    const eligible = rows.filter(account => account.capabilities.quotaForecast)
    const ids = new Set(eligible.map(account => account.id))
    const now = Date.now()
    for (const [id, state] of forecasts) {
      if (!ids.has(id) && (!('report' in state) || state.expiresAt <= now))
        invalidateForecast(id)
    }
    if (visible)
      loadForecasts(eligible)
    for (const account of rows) {
      if (!account.capabilities.quotaForecast)
        invalidateForecast(account.id)
      if (personalStates.has(account.id))
        personalInfo(account)
    }
  }, { flush: 'sync' })

  onScopeDispose(() => {
    for (const request of personalRequests.values())
      request.controller.abort()
    for (const id of forecasts.keys())
      invalidateForecast(id)
  })

  return {
    personalInfo,
    loadPersonalInfo,
    forecast,
    loadForecast,
    invalidateForecast,
  }
}

export function provideAccountInsights(accounts: Ref<Account[]>, showUsage: () => boolean) {
  provide(insightsKey, createAccountInsights(accounts, showUsage))
}

export function useAccountInsights() {
  const { t } = useI18n({ useScope: 'global' })
  const insights = inject(insightsKey)
  if (!insights)
    throw new Error(t('accounts.insights.accountPageRequired'))
  return insights
}
