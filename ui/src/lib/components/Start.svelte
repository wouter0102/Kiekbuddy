<script lang="ts">
  import { t } from '../i18n.svelte';
  import Icon from './Icon.svelte';

  let {
    cardConnected = false,
    hasVolumes = false,
    onLook,
    onSave,
    onFreeSpace,
    onHelp,
    onSettings,
  }: {
    cardConnected?: boolean;
    hasVolumes?: boolean;
    onLook: () => void;
    onSave: () => void;
    onFreeSpace: () => void;
    onHelp: () => void;
    onSettings: () => void;
  } = $props();
</script>

<div class="start-screen">
  <header class="row">
    <button type="button" class="back-link start-settings" onclick={onSettings}><Icon name="settings" /> {t('app.nav.settings')}</button>
    <span class="brand" aria-label="Kiekbuddy"><span class="brand-mark" aria-hidden="true"><Icon name="photos" size={22} /></span><span>Kiekbuddy</span></span>
  </header>
  <main class="start-main">
    <div class="start-kicker">{t('start.kicker')}</div>
    <h1>{t('start.title')}</h1>
    <p class="start-sub">{t('start.sub')}</p>
    <button type="button" class="start-option" class:primary={!cardConnected} onclick={onLook}>
      <span class="start-option-icon" aria-hidden="true"><Icon name="photos" size={30} /></span>
      <span class="grow"><strong>{t('start.lookTitle')}</strong><span>{t('start.lookSub')}</span></span>
      <span class="start-arrow" aria-hidden="true"><Icon name="right" size={28} /></span>
    </button>
    <button type="button" class="start-option" class:primary={cardConnected} onclick={onSave}>
      <span class="start-option-icon" aria-hidden="true"><Icon name="card" size={30} /></span>
      <span class="grow"><strong>{t('start.saveTitle')}</strong><span>{t('start.saveSub')}</span></span>
      {#if cardConnected}<span class="badge warn">{t('start.cardConnected')}</span>{/if}
      <span class="start-arrow" aria-hidden="true"><Icon name="right" size={28} /></span>
    </button>
    <button type="button" class="start-option" onclick={onFreeSpace}>
      <span class="start-option-icon" aria-hidden="true"><Icon name="free" size={30} /></span>
      <span class="grow"><strong>{t('start.freeTitle')}</strong><span>{t('start.freeSub')}</span></span>
      <span class="start-arrow" aria-hidden="true"><Icon name="right" size={28} /></span>
    </button>
    <div class="center" style="margin-top: 28px">
      <button type="button" class="btn btn-secondary" onclick={onHelp}>{t('start.helpChoose')}</button>
    </div>
  </main>
</div>
