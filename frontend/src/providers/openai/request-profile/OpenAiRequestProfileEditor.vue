<script setup lang="ts">
import type { CatalogSelection, CustomSelection, PresetSelection, ProfileOptions, ProfilePreview, ProfileSelection } from './profile'
import type { ProfileChoice } from '@/api'
import type { ProfileEditorProps } from '@/components/request-profile/useProfileEditor'
import { ZButton, ZSegmented, ZSkeleton } from '@codex-proxy/ui'
import { computed, shallowRef, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { refreshOpenAiClientProfileCatalog } from '@/api/modules/settings/profiles'
import ProfileEditorFrame from '@/components/request-profile/ProfileEditorFrame.vue'
import { useProfileEditor } from '@/components/request-profile/useProfileEditor'
import { useRequestState } from '@/composables/useRequestState'
import ClientProfileCatalogFields from './ClientProfileCatalogFields.vue'
import ClientProfileCustomFields from './ClientProfileCustomFields.vue'
import { needsCompanionHeaders, needsProfileInput } from './profile'
import ProfileFields from './ProfileFields.vue'

const props = defineProps<ProfileEditorProps<ProfileSelection>>()
const model = defineModel<ProfileChoice<ProfileSelection> | null | undefined>({ required: true })
const { t } = useI18n({ useScope: 'global' })
const { options, preview, fieldSelection, fieldsDisabled, source, frame, loading, previewing } = useProfileEditor<ProfileSelection, ProfileOptions, ProfilePreview>(
  'openai',
  model,
  props,
  {
    defaultSelection: options => options.presets[0]?.configuration,
    needsInput: needsProfileInput,
  },
)
const refreshRequest = useRequestState()
const refreshing = refreshRequest.loading
const drafts = shallowRef<{ preset?: PresetSelection, catalog?: CatalogSelection, custom?: CustomSelection }>({})
const preset = computed(() => fieldSelection.value?.mode === undefined
  ? fieldSelection.value
  : undefined)
const catalog = computed(() => fieldSelection.value?.mode === 'catalog'
  ? fieldSelection.value
  : undefined)
const custom = computed(() => fieldSelection.value?.mode === 'custom'
  ? fieldSelection.value
  : preset.value?.versionMode === 'fixed'
    ? customFromPreview()
    : undefined)
const catalogError = computed(() => options.value?.catalog.sources
  .filter(item => item.error && (!catalog.value || item.source === (catalog.value.entry.client === 'desktop'
    ? 'desktop'
    : 'cli')))
  .map(item => t('settings.clientProfile.catalog.sourceError', {
    source: item.source === 'desktop'
      ? 'Desktop'
      : 'CLI / Exec',
    error: item.error,
  }))
  .join(' · '))
const policy = computed(() => {
  if (!catalog.value)
    return undefined
  return catalog.value.versionMode === 'latest'
    ? t('settings.clientProfile.catalog.followLatest')
    : t('settings.clientProfile.catalog.fixedReleaseIdentity')
})
const mode = computed({
  get: () => custom.value
    ? 'custom'
    : catalog.value ? 'catalog' : 'preset',
  set: (next: string) => {
    if (fieldsDisabled.value || !options.value || next === mode.value)
      return
    rememberDraft()
    if (next === 'catalog') {
      const entries = options.value.catalog.entries
      const client = preset.value?.cliEntry === 'exec'
        ? 'exec'
        : preset.value?.client
      const entry = entries.find(item => item.client === client && item.environment.startsWith(preset.value?.platform ?? ''))
        ?? entries.find(item => item.client === client)
        ?? entries[0]
      model.value = drafts.value.catalog ?? (entry
        ? { mode: 'catalog', versionMode: 'latest', entry }
        : model.value)
    }
    else if (next === 'preset') {
      const selection = drafts.value.preset ?? options.value.presets[0]?.configuration
      if (selection) {
        model.value = {
          ...selection,
          versionMode: 'latest',
          codexVersion: null,
          desktopVersion: null,
          desktopBuild: null,
        }
      }
    }
    else if (next === 'custom') {
      model.value = drafts.value.custom ?? customFromPreview()
    }
  },
})

watch(() => props.active, (active) => {
  if (!active) {
    refreshRequest.invalidate()
    drafts.value = {}
  }
})

function rememberDraft() {
  const current = fieldSelection.value
  if (current)
    drafts.value = { ...drafts.value, [current.mode ?? 'preset']: current }
}

function customFromPreview(): CustomSelection {
  const identity = preview.value
  return {
    mode: 'custom',
    userAgent: identity?.userAgent ?? '',
    ...(identity && options.value && needsCompanionHeaders(identity.userAgent, options.value)
      ? { originator: identity.originator, codexVersion: identity.codexVersion }
      : {}),
  }
}

function customize() {
  rememberDraft()
  model.value = customFromPreview()
}

async function refreshCatalog() {
  if (!props.active || fieldsDisabled.value || refreshing.value)
    return
  const requestId = refreshRequest.start()
  try {
    const result = await refreshOpenAiClientProfileCatalog<ProfileOptions>(refreshRequest.signal)
    if (refreshRequest.isCurrent(requestId))
      options.value = result
  }
  catch (error) {
    refreshRequest.fail(requestId, error)
  }
  finally {
    refreshRequest.finish(requestId)
  }
}
</script>

<template>
  <ProfileEditorFrame
    v-model="source"
    v-bind="frame"
    :side-by-side="!allowInherit"
    :preview-policy="policy"
    :preview-input-label="custom ? t('settings.clientProfile.catalog.previewAfterUserAgent') : undefined"
    :hide-preview-user-agent="!!custom && frame.showFields"
  >
    <template #source-extra>
      <slot name="source-extra" />
    </template>
    <template v-if="options">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <ZSegmented
          v-model="mode"
          :aria-label="t('settings.clientProfile.catalog.configurationMode')"
          :options="[
            { label: t('settings.clientProfile.catalog.presetMode'), value: 'preset', disabled: !options.presets.length },
            { label: t('settings.clientProfile.catalog.catalogMode'), value: 'catalog', disabled: !options.catalog.entries.length && !drafts.catalog && !catalog },
            { label: t('settings.clientProfile.catalog.customMode'), value: 'custom' },
          ]"
          :disabled="fieldsDisabled"
        />
        <ZButton v-if="!custom" size="small" :loading="refreshing" :disabled="fieldsDisabled || refreshing" @click="refreshCatalog">
          {{ t('settings.clientProfile.catalog.refresh') }}
        </ZButton>
      </div>
      <ClientProfileCatalogFields
        v-if="catalog"
        :model-value="catalog"
        :catalog="options.catalog"
        :preview="preview"
        :previewing="previewing"
        :disabled="fieldsDisabled"
        @update:model-value="model = $event"
      />
      <ClientProfileCustomFields
        v-else-if="custom"
        :model-value="custom"
        :options="options"
        :disabled="fieldsDisabled || (!!preset && previewing)"
        @update:model-value="model = $event"
      />
      <ProfileFields
        v-else
        :model-value="preset ?? null"
        :options="options"
        :disabled="fieldsDisabled"
        :aria-busy="loading || undefined"
        @update:model-value="model = $event"
      />
      <p v-if="!custom && !options.catalog.entries.length" role="status" class="m-0 text-z-sm text-z-text-secondary">
        {{ t('settings.clientProfile.catalog.empty') }}
      </p>
      <p v-if="!custom && catalogError" role="alert" class="m-0 wrap-anywhere text-z-sm text-z-warning">
        {{ t('settings.clientProfile.catalog.refreshFailed', { error: catalogError }) }}
      </p>
    </template>
    <div v-else-if="loading && !allowInherit" class="grid gap-4" aria-hidden="true">
      <div v-for="row in 2" :key="row" class="grid gap-4 sm:grid-cols-2">
        <div v-for="field in 2" :key="field" class="grid gap-2">
          <ZSkeleton class="h-4 w-20" />
          <ZSkeleton class="h-z-control" />
        </div>
      </div>
    </div>
    <template #preview-details>
      <p v-if="preview" class="m-0 wrap-anywhere text-z-xs text-z-text-secondary">
        {{ preview.originator }} · Core {{ preview.codexVersion }}
      </p>
      <ZButton v-if="preview && !custom && frame.showFields" class="self-start" size="small" :disabled="fieldsDisabled || previewing" @click="customize">
        {{ t('settings.clientProfile.catalog.customize') }}
      </ZButton>
    </template>
  </ProfileEditorFrame>
</template>
