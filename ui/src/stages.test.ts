import { describe, expect, it } from 'vitest'

import { printStageLabel } from './stages'

describe('printStageLabel', () => {
  it('localizes known stages', () => {
    expect(printStageLabel('en', 'preparing_ams', 77)).toBe('Preparing AMS')
    expect(printStageLabel('pt-BR', 'preparing_ams', 77)).toBe('Preparando o AMS')
    expect(printStageLabel('en', 'detecting_heatbed_surface_foreign_objects', 74)).toBe('Detecting foreign objects on heatbed')
    expect(printStageLabel('pt-BR', 'adjusting_heatbed_temperature', 50)).toBe('Ajustando a temperatura da mesa')
  })

  it('labels the stages named for codes 67–76 instead of falling back', () => {
    for (const stage of [
      'measuring_rotary_attachment',
      'moving_toolhead_above_purge_chute',
      'cooling_nozzle',
      'moving_toolhead_to_heatbed_center',
      'active_arc_fitting',
      'detecting_hotend_type',
      'detecting_build_plate_alignment',
      'detecting_heatbed_surface_foreign_objects',
      'detecting_heatbed_underside_foreign_objects',
      'pre_extruding',
    ]) {
      expect(printStageLabel('en', stage), stage).not.toBe('Preparing')
      expect(printStageLabel('pt-BR', stage), stage).not.toBe('Preparando')
    }
  })

  it('uses a safe preparing label for unknown active codes', () => {
    expect(printStageLabel('en', undefined, 82)).toBe('Preparing')
    expect(printStageLabel('pt-BR', 'future_stage', 78)).toBe('Preparando')
  })

  it('does not invent a stage when the printer sent none', () => {
    expect(printStageLabel('en')).toBeUndefined()
  })
})
