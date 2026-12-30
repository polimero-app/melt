import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createSSRApp } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { invoke } from '@tauri-apps/api/core'
import App from './App.vue'
import PrintersView from './views/PrintersView.vue'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))

beforeEach(() => {
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => undefined })
  vi.stubGlobal('navigator', { language: 'en' })
  vi.stubGlobal('document', {
    visibilityState: 'visible',
    documentElement: { classList: { toggle: () => undefined } },
    querySelector: () => null,
  })
})

afterEach(() => {
  vi.restoreAllMocks()
  vi.clearAllMocks()
  vi.unstubAllGlobals()
})

async function app() {
  const setup = vi.spyOn(App, 'setup')
  const printersSetup = vi.spyOn(PrintersView, 'setup')
  await renderToString(createSSRApp(App))
  return { shell: setup.mock.results[0]!.value, printers: printersSetup.mock.results[0]!.value }
}

it('keeps removal destructive while allowing neutral confirmations', async () => {
  const { shell: instance, printers } = await app()
  printers.removePrinter('workshop')
  expect(instance.pendingConfirm.value.variant).toBe('danger')
  instance.askConfirmation(
    { title: 'drying.startTitle', description: 'drying.startDescription', confirm: 'drying.startConfirm' },
    {},
    async () => undefined,
    'primary',
  )
  expect(instance.pendingConfirm.value.variant).toBe('primary')
})

it.each(['printer', 'publicCatalogue'] as const)('tracks only the requested firmware source (%s) and clears it after failure', async (source) => {
  const { shell: instance } = await app()
  let fail!: (reason: unknown) => void
  vi.mocked(invoke).mockReturnValueOnce(new Promise((_, reject) => { fail = reject }))
  const pending = source === 'printer'
    ? instance.loadFirmwareUpdates('workshop', true)
    : instance.loadPublicFirmwareCatalogue('workshop')
  expect(instance.firmwareRefreshSource.value).toBe(source)
  expect(instance.firmwareRefreshing.value).toBe(true)

  await instance.loadFirmwareUpdates('workshop', true)
  await instance.loadPublicFirmwareCatalogue('workshop')
  expect(invoke).toHaveBeenCalledOnce()
  fail({ code: 'printerUnreachable' })
  await pending
  expect(instance.firmwareRefreshSource.value).toBeUndefined()
  expect(instance.firmwareRefreshing.value).toBe(false)
  expect(instance.firmwareError.value).toBeTruthy()
})

it('skips automatic printer requests while Android blocks the network and reloads once it returns', async () => {
  const { shell } = await app()
  vi.mocked(invoke).mockResolvedValue({ capabilities: { firmwareUpdateCheck: false } })
  shell.applyNetworkAccess({ foreground: true, permission: 'denied', active: false })

  await shell.selectPrinter('workshop', false, false)
  expect(invoke).not.toHaveBeenCalledWith('printer_capabilities', expect.anything())
  expect(shell.networkNeedsPermission.value).toBe(true)

  shell.applyNetworkAccess({ foreground: true, permission: 'granted', active: true })
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('printer_capabilities', { name: 'workshop' }))
  expect(shell.networkNeedsPermission.value).toBe(false)
})

it('explains only a permission problem and retries through Android', async () => {
  const { shell } = await app()
  shell.applyNetworkAccess({ foreground: false, permission: 'granted', active: false })
  expect(shell.networkNeedsPermission.value).toBe(false)
  shell.applyNetworkAccess({ foreground: true, permission: 'unknown', active: false })
  expect(shell.networkNeedsPermission.value).toBe(true)

  vi.mocked(invoke).mockResolvedValue(undefined)
  await shell.requestNetworkAccess()
  expect(invoke).toHaveBeenCalledWith('request_network_access')
})

const androidFeatures = { discovery: false, cameras: false, plugs: false, files: false, firmware: false, slicers: false, systemNotifications: false, libraryFolder: false }

it('hides features Android has not qualified and loads none of them', async () => {
  const { shell } = await app()
  vi.mocked(invoke).mockImplementation(async (command: string) => {
    if (command === 'app_info') return { version: '0.1.0', modes: ['cli', 'gui'], license: 'AGPL-3.0-only', sourceUrl: '', features: androidFeatures }
    if (command === 'network_access') return { foreground: true, permission: 'granted', active: true }
    if (command === 'configured_printers') return [{ name: 'workshop', driver: 'bambu-lan', host: '10.0.0.2' }]
    if (command === 'printer_capabilities') return { capabilities: { firmwareUpdateCheck: true } }
    return []
  })
  await shell.load()
  expect(shell.sectionTabs.value.map((tab: { view: string }) => tab.view)).toEqual(['printers', 'settings'])
  for (const command of ['camera_list', 'plug_list', 'plug_observations', 'printer_firmware_updates']) {
    expect(invoke).not.toHaveBeenCalledWith(command, expect.anything())
    expect(invoke).not.toHaveBeenCalledWith(command)
  }
})

it('opens manual entry on Android without scanning', async () => {
  const { shell, printers } = await app()
  shell.info.value = { version: '0.1.0', modes: ['cli', 'gui'], license: '', sourceUrl: '', features: androidFeatures }
  vi.mocked(invoke).mockResolvedValue([])
  printers.openAddition()
  expect(invoke).not.toHaveBeenCalledWith('discover_printers')
  expect(printers.printerActionItems({ name: 'workshop' }).map((item: { label: string }) => item.label)).not.toContain('Firmware')
})
