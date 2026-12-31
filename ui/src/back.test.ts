import { afterEach, expect, it, vi } from 'vitest'
import { handleBack } from './back'

afterEach(() => vi.unstubAllGlobals())

it('closes the topmost overlay with Escape before leaving the app', () => {
  vi.stubGlobal('KeyboardEvent', class extends Event { key: string; constructor(type: string, init: { key: string; bubbles: boolean }) { super(type, init); this.key = init.key } })
  const dialog = { dispatchEvent: vi.fn() }
  const leave = vi.fn()
  const withDialog = { querySelectorAll: () => [{ dispatchEvent: vi.fn() }, dialog] } as unknown as Document
  handleBack(withDialog, leave)
  expect(dialog.dispatchEvent).toHaveBeenCalledWith(expect.objectContaining({ type: 'keydown', key: 'Escape', bubbles: true }))
  expect(leave).not.toHaveBeenCalled()

  handleBack({ querySelectorAll: () => [] } as unknown as Document, leave)
  expect(leave).toHaveBeenCalledOnce()
})

it('leaves full screen before closing overlays or the app', () => {
  const exitFullscreen = vi.fn(() => Promise.resolve())
  const dialog = { dispatchEvent: vi.fn() }
  const leave = vi.fn()
  const doc = { fullscreenElement: {}, exitFullscreen, querySelectorAll: () => [dialog] } as unknown as Document
  handleBack(doc, leave)
  expect(exitFullscreen).toHaveBeenCalledOnce()
  expect(dialog.dispatchEvent).not.toHaveBeenCalled()
  expect(leave).not.toHaveBeenCalled()
})

it('closes an open listbox such as the printer dropdown', () => {
  const doc = { querySelectorAll: vi.fn(() => []) } as unknown as Document
  handleBack(doc, vi.fn())
  expect(doc.querySelectorAll).toHaveBeenCalledWith(expect.stringContaining('[role=listbox]'))
})
