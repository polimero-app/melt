<script setup lang="ts">
import { computed } from 'vue'
import type { Hotend } from '../app-types'
import type { Translate } from '../errors'
import { formatDuration } from '../formatting'
import { filamentColor, filamentColorName } from '../presentation'

const { hotend, t } = defineProps<{ hotend: Hotend; t: Translate }>()
const flows = {
  standard: 'control.flowStandard',
  highFlow: 'control.flowHighFlow',
  uFlow: 'control.flowUFlow',
  eFlow: 'control.flowEFlow',
} as const
const materials = {
  stainlessSteel: 'control.materialStainlessSteel',
  hardenedSteel: 'control.materialHardenedSteel',
  tungstenCarbide: 'control.materialTungstenCarbide',
} as const
const color = computed(() => filamentColor(hotend.color))
const colorLabel = computed(() => {
  const name = filamentColorName(hotend.color)
  return name === 'materials.color.unknown' ? t(name) : t('materials.colorLabel', { name: t(name), hex: color.value })
})
</script>

<template>
  <span class="flex min-w-0 items-center gap-3 text-left">
    <span :title="colorLabel" class="shrink-0 text-gray-500 dark:text-gray-400">
      <svg viewBox="0 0 24 36" class="h-9 w-6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" aria-hidden="true">
        <path d="M8 2h8v13H8zM5 5h14M5 9h14M5 13h14M6 24v4l5 6h2l5-6v-4M6 28h12" />
        <rect x="3" y="16" width="18" height="8" rx="1.5" :fill="color" />
      </svg>
      <span class="sr-only">{{ colorLabel }}</span>
    </span>
    <span class="min-w-0 text-xs/5 text-gray-500 dark:text-gray-400">
      <span v-if="hotend.state === 'error'" class="block font-medium text-red-700 dark:text-red-400">{{ t('control.hotendError') }}</span>
      <span v-else-if="hotend.state === 'unknown' || !(hotend.diameterMm || hotend.flow || hotend.material)" class="block">{{ t('control.hotendUnknown') }}</span>
      <span v-if="hotend.diameterMm || hotend.flow" class="flex flex-wrap items-baseline gap-x-2 text-gray-900 dark:text-white">
        <span v-if="hotend.diameterMm" class="font-mono text-sm font-bold">{{ hotend.diameterMm }} mm</span>
        <span v-if="hotend.flow">{{ t(flows[hotend.flow]) }}</span>
      </span>
      <span v-if="hotend.material" class="block">{{ t(materials[hotend.material]) }}</span>
      <span v-if="hotend.printSeconds !== undefined" class="block">{{ t('control.hotendUsed', { duration: formatDuration(hotend.printSeconds) }) }}</span>
    </span>
  </span>
</template>
