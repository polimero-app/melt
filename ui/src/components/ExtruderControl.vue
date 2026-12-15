<script setup lang="ts">
import { computed } from 'vue'
import { PhArrowDown, PhArrowUp, PhCheckCircle, PhArrowLineDown } from '@phosphor-icons/vue'
import type { PrinterStatus } from '../app-types'
import type { Translate } from '../errors'
import Card from './Card.vue'
import CardHeader from './CardHeader.vue'
import Button from './Button.vue'
import HotendDetails from './HotendDetails.vue'

const { status, busy, t } = defineProps<{ status: PrinterStatus; busy: boolean; t: Translate }>()
const emit = defineEmits<{ select: [index: number]; extrude: [index: number, millimeters: number] }>()
const step = 10
const device = computed(() => status.extensions?.['bambu-lan'])
const dual = computed(() => (device.value?.extruderCount ?? 1) > 1)
const active = computed(() => dual.value ? device.value?.activeExtruder : 0)
const available = computed(() => status.state === 'idle' || status.state === 'paused')
const nozzles = computed(() => (dual.value ? [1, 0] : [0]).map(index => {
  const key = dual.value ? (index === 0 ? 'nozzleRight' : 'nozzleLeft') : 'nozzle'
  const temperature = status.controls?.temperatures?.[key]?.currentCelsius
    ?? (dual.value ? undefined : status.temperatures?.nozzle?.currentCelsius)
  return {
    index, temperature,
    label: t(index === 0 ? 'control.extruderRight' : 'control.extruderLeft'),
    hotend: device.value?.hotendRack?.hotends.find(entry => entry.extruder === index),
  }
}))
const selected = computed(() => nozzles.value.find(nozzle => nozzle.index === active.value))
const hint = computed(() => {
  if (!available.value) return t('control.extruderLocked')
  if (!selected.value) return t('control.extruderUnknown')
  if (selected.value.temperature === undefined) return t('control.nozzleUnavailable')
  if (selected.value.temperature < 170) return t('control.extrudeNeedsHeat')
  return ''
})
function move(distance: number) {
  if (selected.value && !busy && !hint.value) emit('extrude', selected.value.index, distance)
}
</script>

<template>
  <Card>
    <CardHeader :title="t('control.extruder')" :icon="PhArrowLineDown">
      <span v-if="!dual" class="font-mono text-sm text-gray-600 dark:text-gray-300">{{ selected?.temperature === undefined ? '—' : Math.round(selected.temperature) }} °C</span>
    </CardHeader>
    <div class="space-y-4 px-4 py-5 sm:p-6">
      <div v-if="dual" class="grid grid-cols-2 gap-2" role="group" :aria-label="t('control.extruder')">
        <button
          v-for="nozzle in nozzles" :key="nozzle.index" type="button"
          :aria-pressed="active === nozzle.index"
          :disabled="busy || !available"
          class="flex flex-col justify-start rounded-md p-3 text-left inset-ring transition disabled:cursor-not-allowed"
          :class="active === nozzle.index
            ? 'bg-cyan-50 text-cyan-800 inset-ring-cyan-600 dark:bg-cyan-400/5 dark:text-cyan-300 dark:inset-ring-cyan-400/70'
            : 'text-gray-700 inset-ring-gray-300 enabled:hover:bg-gray-50 dark:text-gray-300 dark:inset-ring-white/15 dark:enabled:hover:bg-white/5'"
          @click="active !== nozzle.index && emit('select', nozzle.index)"
        >
          <span class="flex w-full flex-wrap items-center justify-between gap-1">
            <span class="flex items-center gap-1 text-sm font-semibold">
              {{ nozzle.label }}
              <PhCheckCircle v-if="active === nozzle.index" weight="fill" class="size-4" aria-hidden="true" />
            </span>
            <span class="font-mono text-xs">{{ nozzle.temperature === undefined ? '—' : Math.round(nozzle.temperature) }} °C</span>
          </span>
          <HotendDetails v-if="nozzle.hotend" class="mt-2" :hotend="nozzle.hotend" :t="t" />
        </button>
      </div>
      <HotendDetails v-else-if="selected?.hotend" :hotend="selected.hotend" :t="t" />
      <div>
        <div class="@container grid grid-cols-2 gap-2">
          <Button v-for="distance in [-step, step]" :key="distance" :disabled="busy || !!hint" @click="move(distance)">
            <component :is="distance < 0 ? PhArrowUp : PhArrowDown" class="size-4 shrink-0" aria-hidden="true" />
            <span>
              {{ t(distance < 0 ? 'control.retract' : 'control.extrude') }}
              <span class="block font-mono text-xs font-normal whitespace-nowrap @[19rem]:inline">{{ step }} mm</span>
            </span>
          </Button>
        </div>
        <p v-if="hint" class="mt-2 text-xs/5 text-gray-500 dark:text-gray-400">{{ hint }}</p>
      </div>
    </div>
  </Card>
</template>
