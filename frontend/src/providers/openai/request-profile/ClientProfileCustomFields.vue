<script setup lang="ts">
import type { CustomSelection, ProfileOptions } from './profile'

import { ZFormItem, ZInput, ZTextarea } from '@codex-proxy/ui'
import { computed, shallowRef } from 'vue'
import { useI18n } from 'vue-i18n'
import { needsCompanionHeaders } from './profile'

const props = defineProps<{ options: ProfileOptions, disabled: boolean }>()
const { t } = useI18n({ useScope: 'global' })
const model = defineModel<CustomSelection>({ required: true })
const manualHeaders = shallowRef<Pick<CustomSelection, 'originator' | 'codexVersion'>>({})
const needsManualHeaders = computed(() => needsCompanionHeaders(model.value.userAgent, props.options))
const userAgent = computed({
  get: () => model.value.userAgent,
  set: (value: string) => {
    if (needsManualHeaders.value)
      manualHeaders.value = { originator: model.value.originator, codexVersion: model.value.codexVersion }
    // 已知客户端的配套头由后端派生，手填值仅用于未知身份的草稿
    model.value = {
      mode: 'custom',
      userAgent: value,
      ...(needsCompanionHeaders(value, props.options)
        ? manualHeaders.value
        : {}),
    }
  },
})

function updateHeader(key: 'originator' | 'codexVersion', value: string) {
  model.value = { ...model.value, [key]: value }
}
</script>

<template>
  <div class="grid min-w-0 gap-4">
    <ZFormItem :label="t('settings.clientProfile.userAgent')" :required="!disabled">
      <ZTextarea v-model="userAgent" :rows="3" :disabled="disabled" :aria-label="t('settings.clientProfile.userAgent')" :placeholder="t('settings.clientProfile.userAgentPlaceholder')" spellcheck="false" autocomplete="off" class="font-mono" />
    </ZFormItem>
    <div v-if="needsManualHeaders" class="grid gap-3">
      <p class="m-0 text-z-sm text-z-text-secondary">
        {{ t('settings.clientProfile.custom.headersRequired') }}
      </p>
      <div class="grid gap-4 sm:grid-cols-2">
        <ZFormItem :label="t('settings.clientProfile.custom.originator')" :required="!disabled">
          <ZInput :model-value="model.originator ?? ''" :disabled="disabled" :aria-label="t('settings.clientProfile.custom.originator')" maxlength="128" :spellcheck="false" autocomplete="off" class="font-mono" @update:model-value="updateHeader('originator', $event)" />
        </ZFormItem>
        <ZFormItem :label="t('settings.clientProfile.coreVersion')" :required="!disabled">
          <ZInput :model-value="model.codexVersion ?? ''" :disabled="disabled" :aria-label="t('settings.clientProfile.coreVersion')" :placeholder="t('settings.clientProfile.custom.coreVersionPlaceholder')" maxlength="64" :spellcheck="false" autocomplete="off" class="font-mono" @update:model-value="updateHeader('codexVersion', $event)" />
        </ZFormItem>
      </div>
    </div>
  </div>
</template>
