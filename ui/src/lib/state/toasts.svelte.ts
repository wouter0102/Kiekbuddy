import { localizeError } from '../i18n.svelte';

export interface Toast {
  id: number;
  message: string;
  kind: 'info' | 'success' | 'warn' | 'err';
}

let nextId = 1;

export const toastState = $state<{ items: Toast[] }>({ items: [] });

export function toast(message: string, kind: Toast['kind'] = 'info', ms = 5000): void {
  const id = nextId++;
  toastState.items = [...toastState.items, { id, message, kind }];
  setTimeout(() => dismissToast(id), ms);
}

export function dismissToast(id: number): void {
  toastState.items = toastState.items.filter((t) => t.id !== id);
}

/** Localized message for a thrown error (ApiError → message + code, otherwise generic). */
export function errorMessage(e: unknown): string {
  if (e && typeof e === 'object' && 'message' in e) {
    const o = e as { message: unknown; code?: unknown };
    const code = typeof o.code === 'string' ? o.code : 'error';
    return localizeError(code, String(o.message));
  }
  return String(e);
}
