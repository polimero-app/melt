/**
 * Android Back: leave full screen, else close the topmost dialog, menu, or
 * listbox as Escape would, or leave the app when nothing is open. Headless UI
 * overlays all close on Escape and render only while open.
 */
export function handleBack(doc: Document, leave: () => void) {
  if (doc.fullscreenElement) return void doc.exitFullscreen()
  const overlays = doc.querySelectorAll('[role=dialog], [role=alertdialog], [role=menu], [role=listbox]')
  const top = overlays[overlays.length - 1]
  if (!top) return leave()
  top.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
}
