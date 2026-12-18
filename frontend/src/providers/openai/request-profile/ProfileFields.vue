<script setup lang="ts">
import type { PresetSelection, ProfileOptions } from './profile'

import { ZFormItem, ZInput, ZSelect } from '@codex-proxy/ui'
import { computed } from 'vue'
import { useI18n } from 'vue-i18n'

const props = defineProps<{
  options: ProfileOptions
  disabled: boolean
}>()

const { t } = useI18n({ useScope: 'global' })

const preset = defineModel<PresetSelection | null>({ required: true })
const platforms = { macos: 'MacOS', linux: 'Linux', windows: 'Windows' }
const presetOptions = computed(() => props.options.presets.map(({ configuration }) => ({
  value: `${configuration.platform}-${configuration.client}`,
  label: `${platforms[configuration.platform]} · ${configuration.client === 'desktop'
    ? 'Desktop'
    : 'CLI'}`,
})))
const currentPreset = computed(() => props.options.presets.find(({ configuration }) =>
  configuration.client === preset.value?.client && configuration.platform === preset.value?.platform,
))
const selectedPreset = computed({
  get: () => {
    return preset.value
      ? `${preset.value.platform}-${preset.value.client}`
      : ''
  },
  set: (value: string) => {
    const selected = props.options.presets.find(({ configuration }) => `${configuration.platform}-${configuration.client}` === value)
    if (selected) {
      preset.value = {
        ...selected.configuration,
        versionMode: selected.automaticAvailable ? 'latest' : 'fixed',
      }
    }
  },
})
const cliEntry = computed({
  get: () => preset.value?.cliEntry ?? 'core',
  set: (value: string) => {
    if (preset.value && (value === 'core' || value === 'tui' || value === 'exec')) {
      preset.value = {
        ...preset.value,
        cliEntry: value === 'core'
          ? null
          : value,
      }
    }
  },
})
const versionLag = computed({
  get: () => preset.value?.versionLag == null
    ? ''
    : String(preset.value.versionLag),
  set: (value: string) => {
    if (preset.value) {
      preset.value = {
        ...preset.value,
        versionLag: value === ''
          ? null
          : Number(value),
      }
    }
  },
})
const versionLagError = computed(() => {
  const value = preset.value?.versionLag
  return value != null && (!Number.isInteger(value) || value < 1 || value > props.options.maxVersionLag)
    ? t('settings.clientProfile.enterIntegerFromTo', { version: props.options.maxVersionLag })
    : ''
})
const terminal = computed({
  get: () => preset.value?.terminal ?? '',
  set: (value: string) => {
    if (preset.value) {
      preset.value = {
        ...preset.value,
        terminal: value === ''
          ? null
          : value,
      }
    }
  },
})
const osVersion = computed({
  get: () => preset.value?.osVersion ?? '',
  set: (value: string) => {
    if (preset.value) {
      preset.value = {
        ...preset.value,
        osVersion: value === ''
          ? null
          : value,
      }
    }
  },
})
</script>

<template>
  <div class="grid gap-4">
    <div class="grid gap-4" :class="preset?.client === 'cli' ? 'sm:grid-cols-2' : undefined">
      <ZFormItem :label="t('settings.clientProfile.clientDefault')">
        <ZSelect v-model="selectedPreset" class="w-full" :options="presetOptions" :disabled="disabled || !options.presets.length" />
      </ZFormItem>
      <ZFormItem v-if="preset?.client === 'cli'" :label="t('settings.clientProfile.cliEntry')">
        <ZSelect
          v-model="cliEntry"
          class="w-full"
          :options="[
            { label: t('settings.clientProfile.coreDefaultIdentity'), value: 'core' },
            { label: t('settings.clientProfile.tuiInteractiveTerminal'), value: 'tui' },
            { label: t('settings.clientProfile.execNonInteractiveExecution'), value: 'exec' },
          ]"
          :disabled="disabled"
        />
      </ZFormItem>
    </div>
    <p v-if="currentPreset?.reason" class="m-0 text-z-sm text-z-text-secondary">
      {{ currentPreset.reason }}
    </p>
    <div class="grid gap-4 sm:grid-cols-2">
      <ZFormItem :label="t('settings.clientProfile.versionLag')" :error="disabled ? undefined : versionLagError">
        <ZInput
          v-model="versionLag"
          :aria-label="t('settings.clientProfile.versionLag')"
          type="number"
          inputmode="numeric"
          min="1"
          :max="options.maxVersionLag"
          step="1"
          :placeholder="t('settings.clientProfile.versionLagHelp', { version: options.maxVersionLag })"
          :disabled="disabled"
        />
      </ZFormItem>
      <div class="grid gap-4" :class="{ 'sm:grid-cols-2': preset?.client === 'desktop' }">
        <ZFormItem :label="t('settings.clientProfile.terminalIdentification')">
          <ZInput
            v-model="terminal"
            :disabled="disabled"
            :aria-label="t('settings.clientProfile.terminalIdentification')"
            :placeholder="t('settings.clientProfile.leaveBlankToUseUnknown')"
            maxlength="128"
            spellcheck="false"
            autocomplete="off"
            class="font-mono"
          />
        </ZFormItem>
        <ZFormItem v-if="preset?.client === 'desktop'" :label="t('settings.clientProfile.systemVersion')">
          <ZInput
            v-model="osVersion"
            :disabled="disabled"
            :aria-label="t('settings.clientProfile.systemVersion')"
            :placeholder="currentPreset?.defaults.osVersion ?? undefined"
            maxlength="128"
            spellcheck="false"
            autocomplete="off"
            class="font-mono"
          />
        </ZFormItem>
      </div>
    </div>
  </div>
</template>
