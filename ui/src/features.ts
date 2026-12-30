import { computed, inject, type ComputedRef, type InjectionKey } from 'vue'

/** What this platform offers; Android hides what its IPC refuses. */
export type Features = {
  discovery: boolean
  cameras: boolean
  plugs: boolean
  files: boolean
  firmware: boolean
  slicers: boolean
  systemNotifications: boolean
  libraryFolder: boolean
}

/** Desktop, and backends that predate feature reporting. */
export const allFeatures: Features = {
  discovery: true,
  cameras: true,
  plugs: true,
  files: true,
  firmware: true,
  slicers: true,
  systemNotifications: true,
  libraryFolder: true,
}

export const featuresKey: InjectionKey<ComputedRef<Features>> = Symbol('features')

export function useFeatures(): ComputedRef<Features> {
  return inject(featuresKey, computed(() => allFeatures))
}
