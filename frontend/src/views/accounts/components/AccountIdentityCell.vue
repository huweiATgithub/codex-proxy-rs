<script setup lang="ts">
import type { AccountInsightIdentity } from '../composables/useAccountInsights'
import type { Account } from '@/api'

import { ZIconButton, ZPopover } from '@codex-proxy/ui'
import { Moon, Sun } from '@lucide/vue'
import { useMediaQuery } from '@vueuse/core'
import { computed } from 'vue'
import { useI18n } from 'vue-i18n'

import AccountPlanBadge from '@/components/account-plan-badge/index.vue'
import DaybreakFlags from '@/components/daybreak-flags/index.vue'
import { accountIdentityLabel } from '@/utils/accountIdentity'
import { stablePresetVisualToneClass } from '@/utils/color'
import { useAccountInsights } from '../composables/useAccountInsights'
import AccountSecondaryText from './AccountSecondaryText.vue'

type AccountIdentity = AccountInsightIdentity & Pick<Account, 'email' | 'planType' | 'planTypeDisplay'>
  & Partial<Pick<Account, 'notes' | 'name' | 'capabilities' | 'upstream'>>

const props = withDefaults(
  defineProps<{
    account: AccountIdentity
    size?: 'md' | 'lg'
    scheduleDuty?: Account['scheduleDuty']
    daybreak?: Account['daybreak']
    showPlan?: boolean
    showNotes?: boolean
    showSubscription?: boolean
    metaSize?: 'xs' | 'sm'
  }>(),
  {
    size: 'md',
    showPlan: false,
    showNotes: false,
    showSubscription: false,
    metaSize: 'sm',
  },
)

const { t } = useI18n({ useScope: 'global' })
const canHover = useMediaQuery('(hover: hover)')
const dutyLabel = computed(() => {
  switch (props.scheduleDuty) {
    case 'onDuty': return t('accounts.schedule.duty.onDuty')
    case 'offDuty': return t('accounts.schedule.duty.offDuty')
    case 'quotaReached': return t('accounts.schedule.duty.quotaReached')
    default: return ''
  }
})
const insights = useAccountInsights()
const personalState = computed(() => insights.personalInfo(props.account))
const personalInfo = computed(() => personalState.value.info)
const subscription = computed(() => personalInfo.value?.subscription)
const subscriptionVisible = computed(() => props.showSubscription && props.account.capabilities?.subscription)

const emailText = computed(() => props.account.email?.trim())
const displayTitle = computed(() => {
  const label = accountIdentityLabel(props.account)
  return props.account.authenticationKind !== 'api_key' && label === emailText.value
    ? label.split('@')[0]
    : label
})

const visibleNotes = computed(() => props.showNotes ? props.account.notes : undefined)

const secondaryText = computed(() => {
  if (visibleNotes.value)
    return visibleNotes.value
  if (props.account.authenticationKind !== 'api_key' && emailText.value !== displayTitle.value)
    return emailText.value
  return undefined
})

const secondaryClass = computed(() => props.size === 'lg' && !visibleNotes.value
  ? 'mt-1 text-z-sm text-z-text-secondary'
  : 'mt-0.5 font-mono text-z-xs leading-4 text-z-text-quaternary')

const initial = computed(() => displayTitle.value.slice(0, 1).toUpperCase())

const avatarSizeClass = computed(() =>
  props.size === 'lg'
    ? 'size-10 text-z-xl'
    : 'size-9 text-z',
)

const avatarToneClass = computed(() => {
  const identity = props.account.id || props.account.email || displayTitle.value
  return stablePresetVisualToneClass(identity)
})
</script>

<template>
  <div class="flex min-w-0 items-center gap-3 @max-md/table:gap-1.5">
    <div
      class="relative inline-flex shrink-0 items-center justify-center rounded-lg font-extrabold"
      :class="[avatarSizeClass, avatarToneClass]"
    >
      {{ initial }}
      <ZPopover v-if="scheduleDuty" class="absolute! -right-0.5 -bottom-0.5 rounded-full bg-z-bg-container" trigger="hover-click" placement="top" role="tooltip" :hover-delay="180">
        <template #reference="{ id, open }">
          <ZIconButton variant="link" size="small" class="size-4! rounded-full!" :aria-label="dutyLabel" :aria-expanded="open" :aria-describedby="open ? id : undefined">
            <component :is="scheduleDuty === 'onDuty' ? Sun : Moon" class="size-3" :class="scheduleDuty === 'onDuty' ? 'text-z-orange-text' : 'text-z-purple-text'" aria-hidden="true" />
          </ZIconButton>
        </template>
        <div class="px-3 py-2 text-z-xs text-z-text">
          {{ dutyLabel }}
        </div>
      </ZPopover>
    </div>
    <div class="min-w-0 flex-1">
      <div class="flex min-w-0 items-center gap-2" :class="showSubscription ? '@max-md/table:flex-wrap @max-md/table:gap-y-1' : undefined">
        <span class="min-w-0 truncate text-z font-heavy text-z-text">
          {{ displayTitle }}
        </span>
        <ZPopover
          v-if="daybreak?.length"
          class="-mx-1 -my-1 shrink-0"
          :trigger="canHover ? 'hover-click' : 'click'"
          role="tooltip"
          placement="top"
          :hover-delay="240"
        >
          <template #reference="{ id, open }">
            <ZIconButton size="small" variant="link" class="h-6! w-auto! min-w-6 px-1!" :aria-expanded="open" :aria-describedby="open ? id : undefined">
              <DaybreakFlags :tiers="daybreak" />
            </ZIconButton>
          </template>
          <DaybreakFlags :tiers="daybreak" explain class="px-3 py-2" />
        </ZPopover>
        <span v-if="showPlan" class="shrink-0" :class="showSubscription ? 'inline-flex max-w-1/2 @max-md/table:max-w-full' : undefined">
          <AccountPlanBadge :wrap="showSubscription" :upstream="account.upstream" :authentication-kind="account.authenticationKind" :plan-type="account.planType" :plan-type-display="account.planTypeDisplay" :size="metaSize" />
        </span>
      </div>
      <AccountSecondaryText
        v-if="secondaryText"
        :text="secondaryText"
        :label="visibleNotes ? t('accounts.identity.notes') : t('accounts.identity.email')"
        :class="secondaryClass"
      />
      <div v-if="subscriptionVisible" class="mt-0.5 flex flex-wrap items-baseline gap-x-1.5 text-z-xs leading-4 text-z-text-tertiary">
        <time v-if="subscription?.expiresAtDisplay" :datetime="subscription.expiresAt" class="tabular-nums whitespace-normal text-z-text-secondary">
          {{ subscription.expiresAtDisplay }}
        </time>
        <span v-else>{{ t('accounts.insights.expiryUnknown') }}</span>
        <button
          type="button"
          class="shrink-0 cursor-pointer rounded-z-sm border-0 bg-z-fill-quaternary px-1.5 py-0.5 text-[10px] leading-3 text-z-link outline-none hover:bg-z-fill-tertiary focus-visible:ring-2 focus-visible:ring-z-control-outline disabled:cursor-wait disabled:opacity-60"
          :aria-label="personalInfo ? t('accounts.insights.refreshSubscription') : t('accounts.insights.readSubscription')"
          :aria-busy="personalState.loading"
          :disabled="personalState.loading"
          @click.stop="insights.loadPersonalInfo(account)"
        >
          {{ personalState.loading ? t('common.status.loading') : personalInfo ? t('accounts.insights.update') : t('accounts.insights.read') }}
        </button>
        <span v-if="personalState.error" role="status" class="text-[10px] text-z-warning-text">{{ personalInfo ? t('accounts.insights.updateFailed') : t('accounts.insights.readFailed') }}</span>
      </div>
    </div>
  </div>
</template>
