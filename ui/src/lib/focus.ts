/**
 * Screens and steps replace each other, and the button that was pressed
 * disappears with the old one. Without this the keyboard and a screen reader
 * are left nowhere: move on to the heading of what is shown now.
 */
export function keepFocus(): () => void {
  let last: HTMLElement | null = null;
  const shown = (el: Element) => el.getClientRects().length > 0;
  const remember = (e: FocusEvent) => {
    last = e.target as HTMLElement;
  };
  const observer = new MutationObserver(() => {
    if (!last || (last.isConnected && shown(last))) return;
    last = null;
    if (document.activeElement && document.activeElement !== document.body && shown(document.activeElement)) return;
    const dialogs = document.querySelectorAll<HTMLElement>('[role=dialog], [role=alertdialog]');
    const scope: ParentNode = dialogs[dialogs.length - 1] ?? document;
    const heading = [...scope.querySelectorAll<HTMLElement>('h1, h2')].find(shown);
    const target = heading ?? (scope instanceof HTMLElement ? scope : null);
    if (!target) return;
    if (!target.hasAttribute('tabindex')) target.tabIndex = -1;
    target.focus({ preventScroll: true });
  });
  document.addEventListener('focusin', remember);
  observer.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['hidden'] });
  return () => {
    document.removeEventListener('focusin', remember);
    observer.disconnect();
  };
}
