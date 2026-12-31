import { computed, inject, type ComputedRef, type InjectionKey } from 'vue'

/** What differs by platform: Android has no slicers and one private library folder. */
export type Features = {
  slicers: boolean
  libraryFolder: boolean
}

/** Desktop, and backends that predate feature reporting. */
export const allFeatures: Features = {
  slicers: true,
  libraryFolder: true,
}

export const featuresKey: InjectionKey<ComputedRef<Features>> = Symbol('features')

export function useFeatures(): ComputedRef<Features> {
  return inject(featuresKey, computed(() => allFeatures))
}
