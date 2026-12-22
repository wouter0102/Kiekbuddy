// Small accessibility helpers shared by modal dialogs (photo viewer and ingest
// wizard). Keeps keyboard focus inside the open dialog and lets Tab / Shift+Tab
// wrap around the focusable controls.

const FOCUSABLE_SELECTOR = [
  'a[href]',
  'area[href]',
  'button:not([disabled])',
  'input:not([disabled]):not([type="hidden"])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  'iframe',
  'object',
  'embed',
  'video[controls]',
  'audio[controls]',
  '[contenteditable="true"]',
  '[tabindex]:not([tabindex="-1"])',
].join(',');

export function focusableWithin(root: HTMLElement): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter((el) => {
    if (el.hasAttribute('disabled') || el.getAttribute('aria-hidden') === 'true') return false;
    if (el.closest('[inert]')) return false;
    const style = window.getComputedStyle(el);
    if (style.display === 'none' || style.visibility === 'hidden' || style.pointerEvents === 'none') {
      return false;
    }
    return el.getClientRects().length > 0;
  });
}

/** Trap Tab / Shift+Tab inside `root`, wrapping from last to first and back. */
export function trapTabKey(e: KeyboardEvent, root: HTMLElement | null): void {
  if (e.key !== 'Tab' || !root) return;
  const items = focusableWithin(root);
  if (items.length === 0) {
    e.preventDefault();
    root.focus({ preventScroll: true });
    return;
  }
  const first = items[0];
  const last = items[items.length - 1];
  const active = document.activeElement as HTMLElement | null;
  const inside = !!active && root.contains(active);
  if (e.shiftKey) {
    if (!inside || active === first || active === root) {
      e.preventDefault();
      last.focus({ preventScroll: true });
    }
  } else if (!inside || active === last || active === root) {
    e.preventDefault();
    first.focus({ preventScroll: true });
  }
}

/** Remember the focused element and focus `dialog`; return a restore callback. */
export function enterDialog(dialog: HTMLElement | null): () => void {
  const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  dialog?.focus({ preventScroll: true });
  return () => {
    const prev = previous;
    if (!prev || !prev.isConnected) return;
    requestAnimationFrame(() => {
      if (prev.isConnected) prev.focus({ preventScroll: true });
    });
  };
}
