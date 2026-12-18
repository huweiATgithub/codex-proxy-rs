<script setup lang="ts">
import type { Account } from '@/api'

import { ZPopover } from '@codex-proxy/ui'
import { CircleAlert } from '@lucide/vue'
import { computed, toRef } from 'vue'
import { useI18n } from 'vue-i18n'
import AccountUsageWindow from '@/components/account-usage-window/index.vue'
import { quotaWindowLabel, quotaWindowPresentation, quotaWindowTokens } from '@/components/account-usage-window/presenter'
import { useAccountQuotaForecast } from '../../composables/useAccountQuotaForecast'
import { useAccountResetCreditsSnapshot } from '../../composables/useAccountResetCredits'
import { groupedAccountQuotaWindows, usageWindowLabels, visibleSummaryQuotaWindows } from '../../constants'
import { useStatusClock } from '../account-status-badge/useStatusClock'
import AccountQuotaWindowDetails from '../AccountQuotaWindowDetails.vue'
import AccountCapacityIndicator from './AccountCapacityIndicator.vue'
import { recentlyUsedQuotaEntry, representativeQuotaWindow, soonestResetCredit, weeklyResetRemaining } from './presenter'

const props = defineProps<{
  account: Account
}>()

const emit = defineEmits<{ showConcurrency: [] }>()
const { t } = useI18n({ useScope: 'global' })

const localUsageOnly = computed(() => props.account.usage.windowKind === 'general')

// 互联列表只展示此 Key 的消费限额，池内各账号的百分比不能代表整个上游
const quotaWindows = computed(() => props.account.upstream?.discovered
  ? props.account.quota.windows.filter(window => window.amount)
  : props.account.quota.windows.filter(window => window.windowSeconds !== 5 * 60 * 60))
const visibleQuotaWindows = computed(() => visibleSummaryQuotaWindows(quotaWindows.value))
const summaryEntries = computed(() => props.account.upstream?.discovered && visibleQuotaWindows.value.length
  ? [
      {
        key: 'upstream-key',
        label: t('accounts.quota.general'),
        windows: visibleQuotaWindows.value,
      },
    ]
  : groupedAccountQuotaWindows(visibleQuotaWindows.value))
const recentUsageEntry = computed(() => recentlyUsedQuotaEntry(
  summaryEntries.value,
  props.account.usage.models,
))
const windows = computed(() => recentUsageEntry.value?.windows ?? [])
const detailHeading = computed(() => recentUsageEntry.value
  ? recentUsageEntry.value.label
  : t('accounts.upstream.quota'))
const detailTitle = computed(() => detailHeading.value ?? (windows.value[0]
  ? quotaWindowLabel(windows.value[0])
  : t('accounts.quota.quotaDetails')))
const currentUsageWindow = computed(() => representativeQuotaWindow(recentUsageEntry.value))
const hasQuotaWindow = computed(() => windows.value.some(window => typeof window.usedPercent === 'number' || window.amount))
const windowItems = computed(() => windows.value.map(window => ({
  window,
  label: quotaWindowLabel(window),
  presentation: quotaWindowPresentation(window, '2px'),
})))
const tokenDisplay = computed(() => {
  const window = currentUsageWindow.value ?? windows.value[0]
  if (window && !localUsageOnly.value) {
    const tokens = quotaWindowTokens(window)
    return tokens && tokens.total > 0
      ? tokens.display
      : null
  }

  const usage = props.account.usage
  return (usage.totalTokens ?? 0) > 0
    ? usage.totalTokensDisplay
    : null
})
const currentUsageDisplay = computed(() => currentUsageWindow.value?.usedPercentDisplay ?? '—')
const tokenUsageLabel = computed(() => {
  const window = currentUsageWindow.value
  if (localUsageOnly.value)
    return t('accounts.quota.localTokens')
  return t('accounts.quota.totalTokensFor', {
    windowLabelDisplay: window
      ? quotaWindowLabel(window)
      : usageWindowLabels.value[props.account.usage.windowKind],
  })
})
const currentUsageTextClass = computed(() => currentUsageWindow.value
  ? quotaWindowPresentation(currentUsageWindow.value, '2px').percentTextClass
  : 'text-z-text-quaternary')
const additionalEntryCount = computed(() => Math.max(summaryEntries.value.length - 1, 0))
const billing = computed(() => props.account.usage.costs.find(cost => cost.currency.toUpperCase() === 'USD'))
const hasForecast = computed(() => props.account.capabilities.quotaForecast)
const { report, loading, error } = useAccountQuotaForecast(toRef(() => props.account), hasForecast)
const forecast = computed(() => report.value?.forecasts.find(item => item.period === 'weekly'))
const now = useStatusClock()
const resetRemaining = computed(() => weeklyResetRemaining(currentUsageWindow.value, now.value.getTime()))
const forecastAvailable = computed(() => forecast.value?.source
  && !forecast.value.unavailableReason
  && Date.parse(forecast.value.source.resetAt) > now.value.getTime()
  && (forecast.value.estimatedTokens !== null || forecast.value.estimatedUsd !== null))
const forecastCaveat = computed(() => [
  forecast.value?.lowSample
    ? t('accounts.insights.lowSample')
    : '',
  forecast.value?.incompleteTokens || forecast.value?.incompleteCost
    ? t('accounts.insights.incompleteData')
    : '',
].filter(Boolean).join(' · '))
const {
  snapshot: resetCredits,
  loading: resetLoading,
  consuming: resetConsuming,
  loadError: resetError,
  ambiguous: resetPending,
  loadCredits,
} = useAccountResetCreditsSnapshot(() => props.account)
const nextCredit = computed(() => soonestResetCredit(resetCredits.value?.credits ?? []))
</script>

<template>
  <div class="box-border grid min-h-16.5 w-full min-w-0 content-center gap-1 py-1.5 text-z-xs leading-4">
    <div class="grid grid-cols-[auto_minmax(0,1fr)_auto] items-baseline gap-x-1.5 gap-y-0.5">
      <template v-if="tokenDisplay">
        <span class="text-z-text-tertiary" :aria-label="tokenUsageLabel">{{ t('common.units.tokens') }}</span>
        <strong class="font-mono font-heavy tabular-nums text-z-text">{{ tokenDisplay }}</strong>
      </template>
      <ZPopover trigger="hover-click" placement="top" :hover-delay="240" class="col-start-3 justify-self-end">
        <template #reference="{ open }">
          <button type="button" aria-haspopup="dialog" :aria-expanded="open" class="inline-flex cursor-pointer items-center gap-1 rounded-sm border-0 bg-transparent p-0 outline-none focus-visible:ring-2 focus-visible:ring-z-control-outline">
            <CircleAlert v-if="billing && account.usage.costEstimateStatus === 'partial'" class="size-3 text-z-warning-text" aria-hidden="true" />
            <strong class="font-mono font-emphasis tabular-nums text-z-text">{{ billing?.estimatedAmountDisplay ?? '—' }}</strong>
          </button>
        </template>
        <div role="dialog" :aria-label="t('accounts.insights.costHelp')" class="grid max-w-48 gap-1 px-3 py-2 text-z-xs leading-4 text-z-text-secondary">
          <span>{{ usageWindowLabels[account.usage.windowKind] }}</span>
          <span v-if="billing && account.usage.costEstimateStatus === 'partial'">{{ t('accounts.insights.partialCost') }}</span>
        </div>
      </ZPopover>

      <template v-if="hasForecast">
        <span class="text-z-text-tertiary">{{ t('accounts.insights.forecast') }}</span>
        <template v-if="forecastAvailable && forecast">
          <span class="inline-flex min-w-0 flex-wrap items-baseline gap-x-1.5 gap-y-0.5">
            <span class="font-mono tabular-nums text-z-text-secondary">{{ forecast.estimatedTokens !== null ? `≈${forecast.estimatedTokensDisplay}` : '—' }}</span>
            <ZPopover v-if="forecastCaveat" trigger="hover-click" placement="top" :hover-delay="240" class="self-center">
              <template #reference="{ open }">
                <button type="button" :aria-label="t('accounts.insights.forecastHelp')" aria-haspopup="dialog" :aria-expanded="open" class="inline-flex size-3.5 shrink-0 cursor-pointer items-center justify-center rounded-sm border-0 bg-transparent p-0 text-z-warning-text outline-none focus-visible:ring-2 focus-visible:ring-z-control-outline">
                  <CircleAlert class="size-3" aria-hidden="true" />
                </button>
              </template>
              <p role="dialog" :aria-label="t('accounts.insights.forecastHelp')" class="m-0 max-w-48 px-3 py-2 text-z-xs leading-4 text-z-text-secondary">{{ forecastCaveat }}</p>
            </ZPopover>
          </span>
          <span class="justify-self-end font-mono tabular-nums text-z-text-secondary">{{ forecast.estimatedUsd !== null ? `≈${forecast.estimatedUsdDisplay}` : '—' }}</span>
        </template>
        <span v-else class="col-span-2 text-z-text-tertiary" :aria-label="loading ? t('accounts.quotaForecast.loadingQuotaForecast') : error || forecast?.unavailableReason || t('accounts.quotaForecast.unpredictableAtMoment')">{{ loading ? t('common.status.loading') : error ? t('common.status.failed') : '—' }}</span>
      </template>
    </div>

    <div v-if="account.capabilities.resetCredits" class="flex flex-wrap items-baseline gap-x-1.5 gap-y-0.5 text-z-text-tertiary">
      <span>{{ t('accounts.insights.resetCredits') }}</span>
      <template v-if="resetCredits">
        <span class="font-emphasis tabular-nums text-z-text-secondary">{{ t('accounts.insights.creditCount', { count: resetCredits.availableCount }) }}</span>
        <template v-if="resetCredits.availableCount > 0">
          <time v-if="nextCredit?.expiresAtDisplay" :datetime="nextCredit.expiresAt ?? undefined" class="tabular-nums text-z-text-secondary">{{ nextCredit.expiresAtDisplay }}</time>
          <span v-else>{{ t('accounts.insights.expiryUnknown') }}</span>
        </template>
      </template>
      <span v-else>{{ t('accounts.insights.notRead') }}</span>
      <button
        type="button"
        class="shrink-0 cursor-pointer rounded-z-sm border-0 bg-z-fill-quaternary px-1.5 py-0.5 text-[10px] leading-3 text-z-link outline-none hover:bg-z-fill-tertiary focus-visible:ring-2 focus-visible:ring-z-control-outline disabled:cursor-wait disabled:opacity-60"
        :aria-label="resetCredits ? t('accounts.quotaReset.refreshCredits') : t('accounts.insights.readResetCredits')"
        :aria-busy="resetLoading"
        :disabled="resetLoading || resetConsuming"
        @click.stop="loadCredits"
      >
        {{ resetLoading ? t('common.status.loading') : resetCredits ? t('accounts.insights.update') : t('accounts.insights.read') }}
      </button>
      <span v-if="resetPending || resetError" class="text-[10px] text-z-warning-text">{{ resetPending ? t('accounts.insights.operationPending') : t('accounts.insights.readFailed') }}</span>
    </div>

    <div v-if="localUsageOnly" class="grid min-w-0 gap-1.5">
      <div class="flex min-w-0 items-start justify-between gap-2 leading-3">
        <span class="truncate text-[10px] font-bold text-z-text-quaternary">{{ usageWindowLabels[account.usage.windowKind] }}</span>
        <AccountCapacityIndicator :capacity="account.capacity" @show-details="emit('showConcurrency')" />
      </div>
      <div class="h-1 w-full rounded-full bg-z-success" aria-hidden="true" />
    </div>
    <div v-else class="mt-0.5 flex min-w-0 items-end gap-2">
      <!-- 保留原有详情入口，容量与使用率独立显示在同一行 -->
      <div class="grid min-w-0 flex-1 grid-cols-[minmax(0,1fr)_auto] gap-x-2">
        <ZPopover class="col-span-full col-start-1 row-start-1 grid! w-full grid-cols-subgrid" trigger="hover-click" placement="right" :offset="12" :hover-delay="240">
          <template #reference="{ open }">
            <button
              type="button"
              class="col-span-full grid w-full min-w-0 grid-cols-subgrid cursor-pointer rounded-sm border-0 bg-transparent p-0 text-left outline-none focus-visible:ring-2 focus-visible:ring-z-control-outline"
              :aria-label="recentUsageEntry ? t('accounts.quota.viewDetails', { detailTitle }) : t('accounts.quota.unavailableHelp')"
              :aria-expanded="open"
              aria-haspopup="dialog"
            >
              <div v-if="hasQuotaWindow" class="col-span-full grid min-w-0 grid-cols-subgrid gap-y-1.5">
                <span class="min-w-0 truncate text-[10px] leading-3 font-bold text-z-text-quaternary">
                  {{ detailTitle }}
                </span>
                <div class="col-span-full grid min-w-0 auto-cols-fr grid-flow-col gap-1">
                  <div
                    v-for="{ window, label, presentation } in windowItems"
                    :key="window.key"
                    class="h-1 w-full overflow-hidden rounded-full bg-z-border-secondary"
                    role="progressbar"
                    :aria-label="label"
                    aria-valuemin="0"
                    aria-valuemax="100"
                    :aria-valuenow="window.stale ? undefined : window.usedPercent ?? undefined"
                    :aria-valuetext="window.usedPercentDisplay"
                  >
                    <div
                      class="h-full rounded-full transition-[width,background-color] duration-200 motion-reduce:transition-none"
                      :class="presentation.barClass"
                      :style="presentation.barStyle"
                    />
                  </div>
                </div>
              </div>
              <AccountUsageWindow
                v-else
                class="col-span-full grid! grid-cols-subgrid"
                :window="windows[0]"
                variant="compact"
                :show-local-value="false"
                :show-percentage="false"
              />
            </button>
          </template>

          <AccountQuotaWindowDetails :label="detailHeading" :windows="windows" />
        </ZPopover>
        <span class="z-1 col-start-2 row-start-1 flex items-baseline gap-2 self-start leading-3">
          <ZPopover v-if="resetRemaining" trigger="hover-click" placement="top" :hover-delay="240">
            <template #reference="{ open }">
              <button type="button" :aria-label="t('accounts.insights.resetRemaining', { remaining: resetRemaining })" aria-haspopup="dialog" :aria-expanded="open" class="cursor-pointer rounded-sm border-0 bg-transparent p-0 font-mono text-[10px] tabular-nums text-z-text-tertiary outline-none focus-visible:ring-2 focus-visible:ring-z-control-outline">
                {{ resetRemaining }}
              </button>
            </template>
            <p role="dialog" :aria-label="t('accounts.quota.resetTime')" class="m-0 max-w-48 px-3 py-2 text-z-xs leading-4 text-z-text-secondary">{{ t('accounts.insights.resetTimeHelp', { resetAtDisplay: currentUsageWindow?.resetAtDisplay }) }}</p>
          </ZPopover>
          <span v-if="currentUsageWindow" class="flex items-baseline gap-1 text-[10px] text-z-text-quaternary" :aria-label="t('accounts.insights.quotaUsed', { window: quotaWindowLabel(currentUsageWindow), usedPercent: currentUsageDisplay })">
            {{ t('accounts.quota.usageRate') }}
            <strong class="font-mono font-emphasis tabular-nums" :class="currentUsageTextClass">{{ currentUsageDisplay }}</strong>
          </span>
          <AccountCapacityIndicator :capacity="account.capacity" @show-details="emit('showConcurrency')" />
        </span>
      </div>
      <span
        v-if="additionalEntryCount > 0"
        :aria-label="t('accounts.quota.moreGroups', { count: additionalEntryCount })"
        class="grid h-5 min-w-5 shrink-0 place-items-center rounded-z bg-current/10 px-1 font-mono text-[9px] font-heavy tabular-nums text-z-text-tertiary"
      >
        +{{ additionalEntryCount }}
      </span>
    </div>
  </div>
</template>
