import { getCurrentWindow } from '@tauri-apps/api/window';
import { invokeStartWindowDrag } from '@/api/window';

export const DRAG_REGION_ATTR = 'data-tauri-drag-region';

const INTERACTIVE_SELECTOR =
  'button, a, input, select, textarea, label, summary, [contenteditable="true"], [role="button"], [role="menuitem"], [role="option"], [data-no-drag]';

const MIN_DRAG_INTERVAL_MS = 250;

export interface DragRegionElementLike {
  getAttribute(name: string): string | null;
  closest(selector: string): DragRegionElementLike | null;
}

export function resolveDragRegion(
  target: DragRegionElementLike | null
): DragRegionElementLike | null {
  if (!target || typeof target.closest !== 'function') return null;

  const region = target.closest(`[${DRAG_REGION_ATTR}]`);
  if (!region) return null;
  if (region.getAttribute(DRAG_REGION_ATTR) === 'false') return null;

  const interactive = target.closest(INTERACTIVE_SELECTOR);
  if (interactive) {
    const explicitRegion = interactive.getAttribute(DRAG_REGION_ATTR);
    if (interactive !== region || explicitRegion === null || explicitRegion === 'false') {
      return null;
    }
  }

  return region;
}

let installed = false;
let lastDragAt = 0;

export function installWindowDragRegions(): () => void {
  if (installed || typeof document === 'undefined') return () => {};
  installed = true;

  const handleMouseDown = (event: MouseEvent) => {
    if (event.button !== 0) return;

    const target = event.target as unknown as DragRegionElementLike | null;
    if (!resolveDragRegion(target)) return;

    event.preventDefault();
    event.stopImmediatePropagation();

    if (event.detail === 2) {
      getCurrentWindow()
        .toggleMaximize()
        .catch(() => {});
      return;
    }

    const now = Date.now();
    if (now - lastDragAt < MIN_DRAG_INTERVAL_MS) return;
    lastDragAt = now;

    invokeStartWindowDrag()
      .catch(() => getCurrentWindow().startDragging())
      .catch(() => {});
  };

  document.addEventListener('mousedown', handleMouseDown, { capture: true });

  return () => {
    if (!installed) return;
    document.removeEventListener('mousedown', handleMouseDown, { capture: true });
    installed = false;
  };
}
