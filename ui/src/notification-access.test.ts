import { expect, it } from 'vitest'
import { notificationNotice } from './notification-access'

it('asks for Android notification permission only when it is missing', () => {
  expect(notificationNotice('desktop', 'prompt')).toBe('none')
  expect(notificationNotice(undefined, 'denied')).toBe('none')
  expect(notificationNotice('android', 'granted')).toBe('foreground')
  expect(notificationNotice('android', 'prompt')).toBe('ask')
  // Android stops showing the prompt after a refusal; only settings can grant it.
  expect(notificationNotice('android', 'denied')).toBe('settings')
})
