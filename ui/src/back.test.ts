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
