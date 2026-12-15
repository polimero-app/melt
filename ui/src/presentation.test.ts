import { describe, expect, it } from 'vitest'
import { acceptsNewWork, activeFilamentMatches, awaitsFirstSample, badgeDotClasses, badgeFillClasses, badgeSurfaceClasses, cameraViewState, filamentColor, filamentColorName, filamentFillPercent, isActiveJobState, lightModeMessageKey, materialSystemLabel, plateLabel, printerStateMessageKey, serialNumberDisplay, shouldRunCamera } from './presentation'
import type { PrinterBadge } from './monitoring'
import { translate } from './i18n'

const allBadges: PrinterBadge[] = ['idle', 'busy', 'error', 'connecting', 'synchronizing', 'reconnecting', 'offline', 'unknown']

describe('badge presentation', () => {
  it('keeps cyan out of connectivity, reserving it for actions and selection', () => {
    for (const map of [badgeDotClasses, badgeSurfaceClasses, badgeFillClasses]) {
      for (const badge of allBadges) expect(map[badge]).not.toMatch(/cyan/)
    }
  })

  it('gives every badge a dark-mode variant so surfaces cannot drift apart', () => {
    for (const badge of allBadges) {
      expect(badgeDotClasses[badge]).toMatch(/dark:/)
      expect(badgeSurfaceClasses[badge]).toMatch(/dark:/)
      expect(badgeFillClasses[badge]).toMatch(/dark:/)
    }
  })

  it('treats only pre-observation states as awaiting a first sample', () => {
    expect(allBadges.filter(awaitsFirstSample)).toEqual(['connecting', 'synchronizing', 'unknown'])
  })

  it('never marks a badge that carries usable telemetry as awaiting', () => {
    for (const badge of ['idle', 'busy', 'reconnecting', 'error', 'offline'] as PrinterBadge[]) {
      expect(awaitsFirstSample(badge)).toBe(false)
    }
  })
})

describe('cameraViewState', () => {
  it('distinguishes live transports from retained snapshots', () => {
    expect(cameraViewState({ loading: false, hasPeer: true, hasMedia: false, hasStreamTransport: false })).toBe('live')
    expect(cameraViewState({ loading: false, hasPeer: false, hasMedia: true, hasStreamTransport: true })).toBe('live')
    expect(cameraViewState({ loading: false, hasPeer: false, hasMedia: true, hasStreamTransport: false })).toBe('snapshot')
  })

  it('reports loading only while no camera media is available', () => {
    expect(cameraViewState({ loading: true, hasPeer: false, hasMedia: false, hasStreamTransport: false })).toBe('loading')
    expect(cameraViewState({ loading: false, hasPeer: false, hasMedia: false, hasStreamTransport: false })).toBe('offline')
  })
})

describe('shouldRunCamera', () => {
  it('requires a supported camera on its own visible view', () => {
    expect(shouldRunCamera('control', 'control', true, true)).toBe(true)
    expect(shouldRunCamera('cameras', 'cameras', true, true)).toBe(true)
    expect(shouldRunCamera('files', 'control', true, true)).toBe(false)
    expect(shouldRunCamera('cameras', 'control', true, true)).toBe(false)
    expect(shouldRunCamera('control', 'control', false, true)).toBe(false)
    expect(shouldRunCamera('control', 'control', true, false)).toBe(false)
  })
})

describe('printerStateMessageKey', () => {
  it('maps supported states and safely falls back for new backend values', () => {
    expect(printerStateMessageKey('printing')).toBe('printerState.printing')
    expect(printerStateMessageKey('not-yet-supported')).toBe('printerState.unknown')
    expect(printerStateMessageKey(undefined)).toBe('printerState.unknown')
  })
})

describe('lightModeMessageKey', () => {
  it('localizes every light mode and falls back for unknown backend values', () => {
    for (const [mode, english, portuguese] of [
      ['on', 'On', 'Acesa'],
      ['off', 'Off', 'Apagada'],
      ['flashing', 'Flashing', 'Piscando'],
      ['unknown', 'Unknown', 'Desconhecida'],
      ['new-backend-value', 'Unknown', 'Desconhecida'],
    ]) {
      expect(translate('en', lightModeMessageKey(mode))).toBe(english)
      expect(translate('pt-BR', lightModeMessageKey(mode))).toBe(portuguese)
    }
  })
})

describe('isActiveJobState', () => {
  it('only treats printing and paused printers as active jobs', () => {
    expect(isActiveJobState('printing')).toBe(true)
    expect(isActiveJobState('paused')).toBe(true)
    expect(isActiveJobState('idle')).toBe(false)
    expect(isActiveJobState('error')).toBe(false)
    expect(isActiveJobState(undefined)).toBe(false)
  })
})

describe('acceptsNewWork', () => {
  it('offers new work after a failed job but not during one or without a known state', () => {
    expect(acceptsNewWork('idle')).toBe(true)
    expect(acceptsNewWork('error')).toBe(true)
    expect(acceptsNewWork('printing')).toBe(false)
    expect(acceptsNewWork('paused')).toBe(false)
    expect(acceptsNewWork('unknown')).toBe(false)
    expect(acceptsNewWork(undefined)).toBe(false)
  })
})

describe('materialSystemLabel', () => {
  it('matches Bambu Studio labels for regular, HT, and external units', () => {
    expect(materialSystemLabel('bambu-lan', 0, 'External spool')).toBe('AMS A')
    expect(materialSystemLabel('bambu-lan', 1, 'External spool')).toBe('AMS B')
    expect(materialSystemLabel('bambu-lan', 25, 'External spool')).toBe('AMS Z')
    expect(materialSystemLabel('bambu-lan', 128, 'External spool')).toBe('AMS HT')
    expect(materialSystemLabel('bambu-lan', 129, 'External spool')).toBe('AMS HT 2')
    expect(materialSystemLabel('bambu-lan', 254, 'External spool')).toBe('External spool')
    expect(materialSystemLabel('bambu-lan', 42, 'External spool')).toBe('AMS 42')
  })

  it('uses Creality CFS naming for Moonraker material systems', () => {
    expect(materialSystemLabel('moonraker', 0, 'External spool')).toBe('CFS')
    expect(materialSystemLabel('moonraker', 0, 'External spool', 2)).toBe('CFS 1')
    expect(materialSystemLabel('moonraker', 1, 'External spool', 2)).toBe('CFS 2')
    expect(materialSystemLabel('moonraker', 254, 'External spool')).toBe('External spool')
  })
})

describe('serialNumberDisplay', () => {
  it('redacts configured serials until explicitly revealed', () => {
    expect(serialNumberDisplay('01P00A123456789', false)).toBe('••••••••')
    expect(serialNumberDisplay('01P00A123456789', true)).toBe('01P00A123456789')
    expect(serialNumberDisplay('', false)).toBe('—')
  })
})

describe('filamentColor', () => {
  it('normalizes Bambu RGB and RGBA colors to opaque CSS colors', () => {
    expect(filamentColor('F6DA5AFF')).toBe('#F6DA5A')
    expect(filamentColor('#7c3aed')).toBe('#7C3AED')
    expect(filamentColor('00000000')).toBe('#9CA3AF')
    expect(filamentColor('not-a-color')).toBe('#9CA3AF')
    expect(filamentColor(undefined)).toBe('#9CA3AF')
  })
})

describe('filamentColorName', () => {
  it('names basic colors and nearby RGB/RGBA shades in both locales', () => {
    for (const [hex, english, portuguese] of [
      ['000000', 'Black', 'Preto'],
      ['FFFFFFFF', 'White', 'Branco'],
      ['808080', 'Gray', 'Cinza'],
      ['FF0000', 'Red', 'Vermelho'],
      ['FF8000', 'Orange', 'Laranja'],
      ['F6DA5AFF', 'Yellow', 'Amarelo'],
      ['008000', 'Green', 'Verde'],
      ['80FF00', 'Lime', 'Verde-lima'],
      ['00FFFF', 'Cyan', 'Ciano'],
      ['008080', 'Teal', 'Verde-azulado'],
      ['0000FF', 'Blue', 'Azul'],
      ['800080', 'Purple', 'Roxo'],
      ['FF00FF', 'Magenta', 'Magenta'],
      ['FFC0CB', 'Pink', 'Rosa'],
      ['964B00', 'Brown', 'Marrom'],
      [' #ff0000ff ', 'Red', 'Vermelho'],
      ['#7c3aed', 'Purple', 'Roxo'],
      ['B0D4FF', 'Blue', 'Azul'],
      ['90EE90', 'Green', 'Verde'],
      ['161616FF', 'Black', 'Preto'],
      ['9CA3AF', 'Gray', 'Cinza'],
    ]) {
      const key = filamentColorName(hex)
      expect(translate('en', key)).toBe(english)
      expect(translate('pt-BR', key)).toBe(portuguese)
    }
    expect(translate('en', 'materials.colorLabel', { name: 'Yellow', hex: filamentColor('F6DA5AFF') }))
      .toBe('Approximate color: Yellow (#F6DA5A)')
    expect(translate('pt-BR', 'materials.colorLabel', { name: 'Amarelo', hex: filamentColor('F6DA5AFF') }))
      .toBe('Cor aproximada: Amarelo (#F6DA5A)')
  })

  it('does not announce the placeholder gray as a known filament color', () => {
    for (const value of [undefined, '', '00000000', 'not-a-color', '#123', '123456789']) {
      expect(filamentColorName(value)).toBe('materials.color.unknown')
      expect(filamentColor(value)).toBe('#9CA3AF')
    }
    expect(translate('en', filamentColorName(undefined))).toBe('Unknown color')
    expect(translate('pt-BR', filamentColorName(undefined))).toBe('Cor desconhecida')
  })
})

describe('plateLabel', () => {
  it('shows a fraction only when the total can contain the index', () => {
    expect(plateLabel(2, 3)).toEqual({ key: 'control.plateOf', values: { index: 2, total: 3 } })
    expect(plateLabel(1, 1)).toEqual({ key: 'control.plateOf', values: { index: 1, total: 1 } })
  })

  it('drops a missing or contradictory total instead of inventing one', () => {
    expect(plateLabel(2, 1)).toEqual({ key: 'control.plate', values: { index: 2 } })
    expect(plateLabel(2, undefined)).toEqual({ key: 'control.plate', values: { index: 2 } })
  })
})

describe('filamentFillPercent', () => {
  it('never draws cached filament as present when the physical slot is empty', () => {
    expect(filamentFillPercent(82, false)).toBe(0)
    expect(filamentFillPercent(undefined, false)).toBe(0)
    expect(filamentFillPercent(82, undefined)).toBe(82)
    expect(filamentFillPercent(82, true)).toBe(82)
  })

  it('uses a full fill when the remaining percentage is unsupported', () => {
    expect(filamentFillPercent(-1)).toBe(100)
    expect(filamentFillPercent(undefined)).toBe(100)
    expect(filamentFillPercent(Number.NaN)).toBe(100)
  })

  it('preserves supported percentages within the display range', () => {
    expect(filamentFillPercent(0)).toBe(0)
    expect(filamentFillPercent(42)).toBe(42)
    expect(filamentFillPercent(120)).toBe(100)
  })
})

describe('activeFilamentMatches', () => {
  it('marks only the reported canonical internal tray, including AMS HT', () => {
    expect(activeFilamentMatches({ state: 'tray', trayIndex: 128 }, 128, 128, 0)).toBe(true)
    expect(activeFilamentMatches({ state: 'tray', trayIndex: 3 }, 0, 2, 0)).toBe(false)
    expect(activeFilamentMatches({ state: 'tray', trayIndex: 3 }, 0, undefined, 0)).toBe(false)
    expect(activeFilamentMatches({ state: 'none' }, 0, 0, 0)).toBe(false)
    expect(activeFilamentMatches(undefined, 0, 0, 0)).toBe(false)
  })

  it('does not guess which external holder is active from a legacy external sentinel', () => {
    expect(activeFilamentMatches({ state: 'external' }, 255, 255, 1)).toBe(true)
    expect(activeFilamentMatches({ state: 'external' }, 255, 255, 2)).toBe(false)
    expect(activeFilamentMatches({ state: 'external' }, 254, 254, 2)).toBe(false)
    expect(activeFilamentMatches({ state: 'external', unitId: 255 }, 255, 255, 2)).toBe(true)
    expect(activeFilamentMatches({ state: 'external', unitId: 255 }, 254, 254, 2)).toBe(false)
  })
})
