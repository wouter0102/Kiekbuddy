<script lang="ts">
  import { onMount } from 'svelte';
  import { t, getLocale } from '../i18n.svelte';
  import type { Backend } from '../types';

  /** `titled`: the screen's heading already says `label`. */
  let { backend, label, titled = false }: { backend: Backend; label: string; titled?: boolean } = $props();
  let done = $state(0);
  let total = $state(0);
  const num = (n: number) => n.toLocaleString(getLocale() === 'en' ? 'en-GB' : 'nl-NL');

  onMount(() => {
    const timer = setInterval(async () => {
      try {
        [done, total] = await backend.task_progress();
      } catch {
        /* only the numbers are missing */
      }
    }, 500);
    return () => clearInterval(timer);
  });
</script>

<div class="check-progress">
  <div class="row" style="gap: 12px; justify-content: center">
    <span class="spinner"></span>
    {#if !titled}<strong>{label}</strong>{/if}
  </div>
  {#if total > 0}
    <div class="progress" role="progressbar" aria-label={label} aria-valuemin="0" aria-valuemax={total} aria-valuenow={done}>
      <span style="width: {Math.min(100, (done / total) * 100)}%"></span>
    </div>
    <div class="muted">{t('cleanup.progress', { done: num(done), total: num(total) })}</div>
  {/if}
</div>

<style>
  .check-progress { max-width: 460px; margin: 24px auto; display: grid; gap: 12px; text-align: center; }
</style>
