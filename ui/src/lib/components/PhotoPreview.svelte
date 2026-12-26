<script lang="ts">
  import Icon from './Icon.svelte';
  // A large view of one photo, to decide before removing or deleting it.
  import { enterDialog, trapTabKey } from '../a11y';
  import type { Backend, CleanupPhoto } from '../types';
  import { t } from '../i18n.svelte';
  import { errorMessage } from '../state/toasts.svelte';
  import { formatDate } from '../format';

  let {
    backend,
    volumeId,
    photo,
    chosen,
    chooseLabel,
    unchooseLabel,
    onToggle,
    onClose,
  }: {
    backend: Backend;
    volumeId: string;
    photo: CleanupPhoto;
    chosen: boolean;
    chooseLabel: string;
    unchooseLabel: string;
    onToggle: () => void;
    onClose: () => void;
  } = $props();

  let src = $state<string | null>(null);
  let failure = $state<string | null>(null);

  $effect(() => {
    const p = photo;
    src = null;
    failure = null;
    if (['mp4', 'mov', 'm4v', 'webm', 'avi', 'mkv', 'wmv', 'mts', 'm2ts', '3gp', 'mpg', 'mpeg'].includes(p.ext.toLowerCase())) {
      failure = t('preview.video');
      return;
    }
    (p.photo_id != null ? backend.photo_image(p.photo_id, 'preview') : backend.card_photo(volumeId, p.rel_path))
      .then((found) => { if (p === photo) src = found; })
      .catch((e) => { if (p === photo) failure = errorMessage(e); });
  });

  function modal(node: HTMLElement) {
    const restore = enterDialog(node);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') { e.preventDefault(); onClose(); }
      else if (e.key === 'Tab') trapTabKey(e, node);
    };
    node.addEventListener('keydown', onKey);
    return { destroy() { node.removeEventListener('keydown', onKey); restore(); } };
  }
</script>

<div class="preview-back" use:modal tabindex="-1" role="dialog" aria-modal="true" aria-label="{t('cleanup.previewAria')} {photo.filename}">
  <div class="preview-box">
    <div class="row between wrap" style="margin-bottom: 10px">
      <strong style="font-size: 18px">{photo.filename}</strong>
      <button type="button" class="btn btn-secondary btn-sm" onclick={onClose}><Icon name="close" /> {t('common.close')}</button>
    </div>
    {#if failure}<div class="callout err">{failure}</div>
    {:else if src}<img {src} alt={photo.filename} />
    {:else}<div class="center" style="padding: 60px"><span class="spinner"></span></div>{/if}
    <div class="row wrap" style="margin-top: 12px">
      <span class="small muted">{photo.taken_local ? formatDate(photo.taken_local.slice(0, 10)) : t('common.unknownDate')} · {Math.round(photo.size_bytes / 1024 / 10) / 100} MB</span>
      <span class="grow"></span>
      <button type="button" class="btn {chosen ? 'btn-danger' : 'btn-primary'}" onclick={onToggle}>{chosen ? unchooseLabel : chooseLabel}</button>
    </div>
  </div>
</div>

<style>
  .preview-back { position: fixed; inset: 0; z-index: 120; background: rgba(19, 23, 26, 0.82); display: grid; place-items: center; padding: 24px; }
  .preview-box { width: min(980px, 94vw); max-height: 92vh; overflow: auto; background: var(--surface); color: var(--ink); border-radius: 20px; padding: 20px 22px; }
  img { max-width: 100%; max-height: 68vh; border-radius: 12px; display: block; margin: 0 auto; }
</style>
