export type NotificationAccess = 'granted' | 'denied' | 'prompt'

/**
 * What the notification settings say on Android: nothing on desktop, which
 * needs no permission; otherwise ask, point to Android's settings after a
 * refusal, or note that alerts only arrive while Melt is open.
 */
export function notificationNotice(platform: string | undefined, access: NotificationAccess) {
  if (platform !== 'android') return 'none'
  if (access === 'granted') return 'foreground'
  return access === 'denied' ? 'settings' : 'ask'
}
