import type { MessageKey } from './i18n'
import type { PrinterBadge } from './monitoring'

// system.md: badge colors and labels stay synchronized across every surface.
// Declaring all three as `Record<PrinterBadge, string>` in one file makes a
// newly added badge a build error instead of a silently mismatched color.
//
// Cyan is reserved for actions and selection, so no connectivity state uses it:
// `synchronizing` awaits its first sample and reads as muted gray, same as
// `connecting` and `unknown`.

/** Nav strip dots: a filled circle with a soft halo ring. */
export const badgeDotClasses: Record<PrinterBadge, string> = {
  idle: 'bg-green-500 ring-green-500/10 dark:bg-green-400 dark:ring-green-400/10',
  busy: 'bg-yellow-500 ring-yellow-500/10 dark:bg-yellow-400 dark:ring-yellow-400/10',
  error: 'bg-red-600 ring-red-600/20 dark:bg-red-500 dark:ring-red-500/20',
  // Hollow pulsing ring: shape, not only hue, separates it from filled gold `busy`.
  reconnecting: 'animate-pulse bg-transparent ring-amber-500 motion-reduce:animate-none dark:ring-amber-400',
  connecting: 'bg-gray-400 ring-gray-400/10 dark:bg-gray-500 dark:ring-gray-500/10',
  synchronizing: 'bg-gray-400 ring-gray-400/10 dark:bg-gray-500 dark:ring-gray-500/10',
  offline: 'bg-red-500 ring-red-500/10 dark:bg-red-400 dark:ring-red-400/10',
  unknown: 'bg-gray-400 ring-gray-400/10 dark:bg-gray-500 dark:ring-gray-500/10',
}

/** StatusBadge surface: background plus label color. */
export const badgeSurfaceClasses: Record<PrinterBadge, string> = {
  idle: 'bg-green-100 text-green-700 dark:bg-green-400/10 dark:text-green-400',
  busy: 'bg-yellow-100 text-yellow-800 dark:bg-yellow-400/10 dark:text-yellow-500',
  error: 'bg-red-600 text-white dark:bg-red-500 dark:text-white',
  reconnecting: 'bg-amber-100 text-amber-800 dark:bg-amber-400/10 dark:text-amber-400',
  connecting: 'bg-gray-100 text-gray-600 dark:bg-gray-400/10 dark:text-gray-400',
  synchronizing: 'bg-gray-100 text-gray-600 dark:bg-gray-400/10 dark:text-gray-400',
  offline: 'bg-red-100 text-red-700 dark:bg-red-400/10 dark:text-red-400',
  unknown: 'bg-gray-100 text-gray-600 dark:bg-gray-400/10 dark:text-gray-400',
}

/** StatusBadge inline dot, drawn as an SVG circle on the surface above. */
export const badgeFillClasses: Record<PrinterBadge, string> = {
  idle: 'fill-green-500 dark:fill-green-400',
  busy: 'fill-yellow-500 dark:fill-yellow-400',
  error: 'fill-white dark:fill-white',
  reconnecting: 'fill-amber-500 dark:fill-amber-400',
  connecting: 'fill-gray-400 dark:fill-gray-500',
  synchronizing: 'fill-gray-400 dark:fill-gray-500',
  offline: 'fill-red-500 dark:fill-red-400',
  unknown: 'fill-gray-400 dark:fill-gray-500',
}

/** Badges that mean "no sample observed yet", not "this printer failed". */
export function awaitsFirstSample(badge: PrinterBadge): boolean {
  return badge === 'connecting' || badge === 'synchronizing' || badge === 'unknown'
}

export type CameraViewState = 'live' | 'snapshot' | 'loading' | 'offline'

/** A viewer streams only while its own view is shown and the window is visible. */
export function shouldRunCamera(activeView: string, viewerView: string, documentVisible: boolean, supported: boolean): boolean {
  return activeView === viewerView && documentVisible && supported
}

export function cameraViewState(input: {
  loading: boolean
  hasPeer: boolean
  hasMedia: boolean
  hasStreamTransport: boolean
}): CameraViewState {
  if (input.hasPeer || (input.hasMedia && input.hasStreamTransport)) return 'live'
  if (input.hasMedia) return 'snapshot'
  return input.loading ? 'loading' : 'offline'
}

const printerStateKeys: Record<string, MessageKey> = {
  idle: 'printerState.idle',
  printing: 'printerState.printing',
  paused: 'printerState.paused',
  error: 'printerState.error',
  unknown: 'printerState.unknown',
}

export function printerStateMessageKey(state: string | undefined): MessageKey {
  return printerStateKeys[state ?? 'unknown'] ?? 'printerState.unknown'
}

const lightModeKeys: Record<string, MessageKey> = {
  on: 'control.lightOn',
  off: 'control.lightOff',
  flashing: 'control.lightFlashing',
  unknown: 'control.lightUnknown',
}

export function lightModeMessageKey(mode: string): MessageKey {
  return lightModeKeys[mode] ?? 'control.lightUnknown'
}

export function isActiveJobState(state: string | undefined): boolean {
  return state === 'printing' || state === 'paused'
}

// A failed job leaves a ready printer in `error`, so a new job, motion and
// temperature targets stay on offer there. The backend applies the same rule,
// and a printer with an actual fault refuses the command itself.
export function acceptsNewWork(state: string | undefined): boolean {
  return state === 'idle' || state === 'error'
}

export function materialSystemLabel(driver: string, id: number, externalLabel: string, unitCount = 1): string {
  if (id >= 254) return externalLabel
  if (driver === 'moonraker') return unitCount > 1 ? `CFS ${id + 1}` : 'CFS'
  if (id >= 128 && id < 153) return id === 128 ? 'AMS HT' : `AMS HT ${id - 127}`
  if (id >= 0 && id < 26) return `AMS ${String.fromCharCode('A'.charCodeAt(0) + id)}`
  return `AMS ${id}`
}

export function serialNumberDisplay(serial: string, revealed: boolean): string {
  if (!serial) return '—'
  return revealed ? serial : '••••••••'
}

function normalizedFilamentColor(value: string | undefined): string | undefined {
  const hex = value?.trim().replace(/^#/, '')
  if (!hex || !/^(?:[\da-f]{6}|[\da-f]{8})$/i.test(hex) || hex.toUpperCase() === '00000000') return undefined
  return `#${hex.slice(0, 6).toUpperCase()}`
}

export function filamentColor(value: string | undefined): string {
  return normalizedFilamentColor(value) ?? '#9CA3AF'
}

export function filamentColorName(value: string | undefined): MessageKey {
  const hex = normalizedFilamentColor(value)
  if (!hex) return 'materials.color.unknown'
  const red = parseInt(hex.slice(1, 3), 16)
  const green = parseInt(hex.slice(3, 5), 16)
  const blue = parseInt(hex.slice(5, 7), 16)
  const max = Math.max(red, green, blue)
  const min = Math.min(red, green, blue)
  const delta = max - min
  if (max < 40) return 'materials.color.black'
  if (min > 230) return 'materials.color.white'
  if (delta < 25) return 'materials.color.gray'
  const hue = 60 * (max === red
    ? ((green - blue) / delta + 6) % 6
    : max === green ? (blue - red) / delta + 2 : (red - green) / delta + 4)
  const lightness = (max + min) / 510
  // ponytail: broad hue families, not vendor color names; keep the exact hex in the UI.
  if (hue < 15 || hue >= 345) return lightness > 0.65 ? 'materials.color.pink' : 'materials.color.red'
  if (hue < 45) return lightness < 0.45 ? 'materials.color.brown' : 'materials.color.orange'
  if (hue < 70) return 'materials.color.yellow'
  if (hue < 100) return 'materials.color.lime'
  if (hue < 165) return 'materials.color.green'
  if (hue < 195) return max < 180 ? 'materials.color.teal' : 'materials.color.cyan'
  if (hue < 255) return 'materials.color.blue'
  if (hue < 290 || max < 180) return 'materials.color.purple'
  return lightness > 0.65 ? 'materials.color.pink' : 'materials.color.magenta'
}

export type ActiveFilament =
  | { state: 'none' }
  | { state: 'tray'; trayIndex: number }
  | { state: 'external'; unitId?: number }

export function activeFilamentMatches(active: ActiveFilament | undefined, unitId: number, trayIndex: number | undefined, externalUnitCount: number): boolean {
  if (active?.state === 'tray') return active.trayIndex === trayIndex
  if (active?.state === 'external' && unitId >= 254) {
    return active.unitId === unitId || (active.unitId === undefined && externalUnitCount === 1)
  }
  return false
}

export function filamentFillPercent(value: number | undefined, present?: boolean): number {
  if (present === false) return 0
  if (value === undefined || !Number.isFinite(value) || value < 0) return 100
  return Math.min(value, 100)
}

// Bambu reports the project plate number alongside the job's own plate
// count, so "plate 2 of 1" is real data — just not a meaningful fraction.
export function plateLabel(index: number, total: number | undefined): { key: MessageKey; values: Record<string, number> } {
  return total !== undefined && total >= index
    ? { key: 'control.plateOf', values: { index, total } }
    : { key: 'control.plate', values: { index } }
}
