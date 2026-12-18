<script setup lang="ts">
import type { Account } from '@/api'
import { computed } from 'vue'
import { useI18n } from 'vue-i18n'
import { useAccountInsights } from '../composables/useAccountInsights'

const props = defineProps<{ account: Account }>()
const { t } = useI18n({ useScope: 'global' })
const insights = useAccountInsights()
const personalState = computed(() => insights.personalInfo(props.account))
const personalInfo = computed(() => personalState.value.info)
const subscription = computed(() => personalInfo.value?.subscription)
</script>

<template>
  <div class="mt-0.5 flex flex-wrap items-baseline gap-x-1.5 text-z-xs leading-4 text-z-text-tertiary">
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
</template>
