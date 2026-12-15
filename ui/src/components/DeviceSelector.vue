<script setup lang="ts" generic="T extends number | string">
import { PhCheck } from '@phosphor-icons/vue'

defineProps<{
  label: string
  options: readonly { value: T; label: string }[]
  current: T
  disabled: boolean
}>()
const emit = defineEmits<{ select: [value: T] }>()
</script>

<template>
  <div role="group" :aria-label="label" class="flex flex-wrap gap-1 rounded-lg bg-gray-100 p-1 dark:bg-gray-950/40">
    <button
      v-for="option in options" :key="option.value" type="button"
      :aria-pressed="current === option.value" :disabled="disabled"
      class="flex min-h-9 flex-1 items-center justify-center gap-1.5 rounded-md px-2 text-sm whitespace-nowrap font-medium transition disabled:cursor-not-allowed"
      :class="current === option.value
        ? 'bg-white text-cyan-800 shadow-xs inset-ring inset-ring-gray-200 dark:bg-cyan-400/15 dark:text-cyan-300 dark:inset-ring-cyan-400/30'
        : 'text-gray-600 enabled:hover:bg-gray-200 disabled:opacity-60 dark:text-gray-300 dark:enabled:hover:bg-white/5'"
      @click="current !== option.value && emit('select', option.value)"
    >
      <PhCheck v-if="current === option.value" class="size-4 shrink-0" weight="bold" aria-hidden="true" />
      {{ option.label }}
    </button>
  </div>
</template>
