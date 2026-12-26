<script lang="ts">
  import Icon from './Icon.svelte';
  import type { Backend, Settings } from '../types';
  import { toast, errorMessage } from '../state/toasts.svelte';
  import { helpTopics, t } from '../i18n.svelte';

  let { backend, settings }: { backend: Backend; settings: Settings | null } = $props();

  let query = $state('');

  let results = $derived.by(() => {
    const topics = helpTopics();
    const q = query.trim().toLowerCase();
    if (!q) return topics;
    const words = q.split(/\s+/).filter((w) => w.length > 1);
    return topics.filter((topic) => {
      const hay = `${topic.title} ${topic.keywords.join(' ')} ${topic.body}`.toLowerCase();
      return words.every((w) => hay.includes(w));
    });
  });

  // ---- question for the administrator -------------------------------------------
  let questionText = $state('');
  let savingQuestion = $state(false);
  let questionSaved = $state(false);
  let savedQuestion = $state('');
  let questionError = $state<string | null>(null);

  async function saveQuestion() {
    const text = questionText.trim();
    if (!text || savingQuestion) return;
    savingQuestion = true;
    questionError = null;
    questionSaved = false;
    try {
      await backend.ask_question(text, 'hulp');
      savedQuestion = text;
      questionText = '';
      questionSaved = true;
    } catch (e) {
      questionError = errorMessage(e);
    } finally {
      savingQuestion = false;
    }
  }

  /** Open the mail app with the saved question pre-filled for the administrator. */
  async function mailQuestion() {
    if (!workerEmail || !savedQuestion) return;
    const subject = t('help.mailQuestionSubject');
    const body = `${savedQuestion}\n`;
    try {
      await backend.open_external(
        `mailto:${workerEmail}?subject=${encodeURIComponent(subject)}&body=${encodeURIComponent(body)}`
      );
    } catch (e) {
      toast(errorMessage(e), 'err');
    }
  }

  let workerName = $derived(settings?.worker_name || t('common.workerFallback'));
  let workerNameCap = $derived(settings?.worker_name || t('common.workerFallbackCap'));
  let workerEmail = $derived((settings?.worker_email ?? '').trim());

  async function mailWorker() {
    if (!workerEmail) return;
    try {
      await backend.open_external(`mailto:${workerEmail}`);
    } catch (e) {
      toast(errorMessage(e), 'err');
    }
  }
</script>

<div class="page-head">
  <h1>{t('help.title')}</h1>
</div>

<div class="split">
  <section class="stack" aria-label={t('help.sectionAria')}>
    <div class="card card-flat">
      <label class="field">
        <span style="font-weight: 700; font-size: 18px">{t('help.searchTitle')}</span>
        <input class="input" type="search" placeholder={t('help.searchPlaceholder')} bind:value={query} />
      </label>
      {#if query.trim() && results.length === 0}
        <div class="callout warn" style="margin-top: 12px">
          {t('help.noResult', { name: workerName })}
        </div>
      {/if}
    </div>

    {#each results as topic (topic.id)}
      <article class="card topic">
        <h2>{topic.title}</h2>
        <p>{topic.body}</p>
      </article>
    {/each}

    <div class="card question-card">
      <h2>{t('help.askTitle')}</h2>
      <p class="small muted">{t('help.askSub')}</p>
      <label class="field">
        <span class="sr-only">{t('help.questionLabel')}</span>
        <textarea
          class="textarea"
          rows="3"
          maxlength="1000"
          placeholder={t('help.questionPlaceholder')}
          aria-label={t('help.questionLabel')}
          bind:value={questionText}
          oninput={() => { questionSaved = false; questionError = null; }}
        ></textarea>
      </label>
      {#if questionSaved}
        <div class="callout ok" role="status" style="margin-top: 10px">
          <div>{t('help.questionSaved', { name: workerNameCap })}</div>
          {#if workerEmail}
            <div style="margin-top: 8px">
              <button class="btn btn-secondary btn-sm" onclick={mailQuestion}>{t('help.mailQuestion', { name: workerName })}</button>
            </div>
          {/if}
        </div>
      {/if}
      {#if questionError}
        <div class="callout err" role="alert" style="margin-top: 10px">{questionError}</div>
      {/if}
      <div class="row" style="margin-top: 10px">
        <button class="btn btn-primary" disabled={savingQuestion || !questionText.trim()} onclick={saveQuestion}>
          {#if savingQuestion}<span class="spinner" style="border-color: rgba(255, 255, 255, 0.4); border-top-color: #fff"></span>{/if}
          {t('help.questionSave')}
        </button>
      </div>
    </div>

  </section>

  <aside class="stack" aria-label={t('help.contactAria')}>
    <div class="card contact-card">
      <div class="avatar" aria-hidden="true"><Icon name="mail" /></div>
      <h2>{t('help.contactTitle', { name: workerName })}</h2>
      {#if workerEmail}
        <p class="email"><a href={`mailto:${workerEmail}`}>{workerEmail}</a></p>
        <button class="btn mail-btn" onclick={mailWorker}>{t('help.mailWorker', { name: workerName })}</button>
        <p class="muted" style="margin-top: 12px">{t('help.contactTip')}</p>
      {:else}
        <p class="muted">{t('help.contactNoEmail')}</p>
      {/if}
    </div>
  </aside>
</div>

<style>
  .topic h2 { font-size: 21px; margin-bottom: 8px; }
  .topic p:last-child { margin-bottom: 0; }
  .question-card { border-color: var(--primary); }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
  .contact-card { background: linear-gradient(135deg, #2f6f73, #25575a); color: #f6f3ec; border: none; }
  .contact-card h2 { color: #fff; }
  .contact-card .muted { color: #d9e7e4; margin-bottom: 0; }
  .contact-card .avatar { width: 56px; height: 56px; border-radius: 16px; background: rgba(255, 255, 255, 0.16); display: grid; place-items: center; font-size: 28px; margin-bottom: 12px; }
  .email { font-size: 20px; font-weight: 800; margin: 4px 0 12px; overflow-wrap: anywhere; }
  .email a { color: #fff; }
  .mail-btn { background: #f6f3ec; color: #1e2a32; border-color: #f6f3ec; width: 100%; }
  .mail-btn:hover { background: #fff; }
</style>
