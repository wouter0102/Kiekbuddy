<script lang="ts">
  import Icon from './Icon.svelte';
  import type { Backend, FolderNode } from '../types';
  import { t } from '../i18n.svelte';

  // File-browser-style folder tree for one drive: lazy-loaded subfolders,
  // checkboxes for choosing folders. Choosing a folder includes everything
  // below it, so selecting a parent drops child selections.
  let {
    backend,
    volumeId,
    roots,
    onchange,
  }: {
    backend: Backend;
    volumeId: string;
    /** Selected folders (paths relative to the volume root). */
    roots: string[];
    onchange: (roots: string[]) => void;
  } = $props();

  type Entry = FolderNode[] | 'loading' | 'error';
  let children = $state<Record<string, Entry>>({});
  let expanded = $state<Record<string, boolean>>({});

  async function load(rel: string) {
    const cur = children[rel];
    if (cur !== undefined && cur !== 'error') return;
    children = { ...children, [rel]: 'loading' };
    try {
      const list = await backend.browse_folders(volumeId, rel === '' ? null : rel);
      children = { ...children, [rel]: list };
    } catch {
      children = { ...children, [rel]: 'error' };
    }
  }

  let lastVolume = '';
  $effect(() => {
    if (volumeId !== lastVolume) {
      lastVolume = volumeId;
      children = {};
      expanded = {};
      void load('');
    }
  });

  let rootState = $derived<Entry | undefined>(children['']);

  function isCovered(rel: string): boolean {
    return roots.some((r) => r === rel || rel.startsWith(`${r}/`));
  }
  function isCoveredByAncestor(rel: string): boolean {
    return roots.some((r) => r !== rel && rel.startsWith(`${r}/`));
  }
  function toggle(rel: string) {
    if (isCoveredByAncestor(rel)) return;
    if (roots.includes(rel)) {
      onchange(roots.filter((r) => r !== rel));
    } else {
      const next = roots.filter((r) => !r.startsWith(`${rel}/`));
      onchange([...next, rel]);
    }
  }
  function toggleExpand(rel: string) {
    const open = !expanded[rel];
    expanded = { ...expanded, [rel]: open };
    if (open) void load(rel);
  }

  interface Row {
    node: FolderNode;
    depth: number;
  }
  let rows = $derived.by<Row[]>(() => {
    const out: Row[] = [];
    const walk = (parent: string, depth: number) => {
      const list = children[parent];
      if (!Array.isArray(list)) return;
      for (const node of list) {
        out.push({ node, depth });
        if (expanded[node.rel_path]) walk(node.rel_path, depth + 1);
      }
    };
    walk('', 0);
    return out;
  });
</script>

<div class="folder-tree" role="tree" aria-label={t('settings.locFoldersTreeAria')}>
  {#if rootState === 'loading' || rootState === undefined}
    <p class="small muted tree-note"><span class="spinner"></span> {t('settings.locTreeLoading')}</p>
  {:else if rootState === 'error'}
    <p class="callout err">{t('settings.locTreeLoadError')}</p>
  {:else if rootState.length === 0}
    <p class="small muted tree-note">{t('settings.locTreeNoFolders')}</p>
  {:else}
    <ul class="tree-list" role="group">
      {#each rows as row (row.node.rel_path)}
        {@const covered = isCovered(row.node.rel_path)}
        {@const byAncestor = isCoveredByAncestor(row.node.rel_path)}
        {@const open = !!expanded[row.node.rel_path]}
        {@const sub = children[row.node.rel_path]}
        <li role="treeitem" aria-expanded={row.node.has_children ? open : undefined}>
          <div class="tree-row" style={`padding-left: ${row.depth * 22}px`}>
            {#if row.node.has_children}
              <button
                type="button"
                class="tree-toggle"
                onclick={() => toggleExpand(row.node.rel_path)}
                aria-label={open ? t('settings.locTreeCollapse') : t('settings.locTreeExpand')}
                aria-expanded={open}
              ><Icon name={open ? 'down' : 'right'} /></button>
            {:else}
              <span class="tree-toggle spacer" aria-hidden="true"></span>
            {/if}
            <label class="tree-check" title={byAncestor ? t('settings.locTreeIncludedByParent') : undefined}>
              <input
                type="checkbox"
                checked={covered}
                disabled={byAncestor}
                onchange={() => toggle(row.node.rel_path)}
              />
              <span aria-hidden="true" class="folder-icon"><Icon name="folder" /></span>
              <span class="tree-name">{row.node.name}</span>
            </label>
          </div>
          {#if open && row.node.has_children}
            {#if sub === 'loading' || sub === undefined}
              <p class="small muted tree-note" style={`padding-left: ${(row.depth + 1) * 22 + 30}px`}>
                <span class="spinner"></span> {t('settings.locTreeLoading')}
              </p>
            {:else if sub === 'error'}
              <p class="small err tree-note" style={`padding-left: ${(row.depth + 1) * 22 + 30}px`}>
                {t('settings.locTreeError')}
              </p>
            {:else if sub.length === 0}
              <p class="small muted tree-note" style={`padding-left: ${(row.depth + 1) * 22 + 30}px`}>
                {t('settings.locTreeEmpty')}
              </p>
            {/if}
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .folder-tree {
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--surface);
    padding: 8px;
    max-height: 340px;
    overflow: auto;
    margin-top: 8px;
  }
  .tree-list { list-style: none; margin: 0; padding: 0; }
  .tree-row { display: flex; align-items: center; gap: 2px; min-height: 34px; }
  .tree-toggle {
    width: 28px; height: 28px; border: none; background: transparent; border-radius: 6px;
    cursor: pointer; font-size: 15px; color: var(--muted); display: grid; place-items: center; padding: 0; flex: none;
  }
  .tree-toggle:hover { background: var(--primary-soft); color: var(--ink); }
  .tree-toggle.spacer { cursor: default; pointer-events: none; }
  .tree-check { display: flex; align-items: center; gap: 8px; cursor: pointer; padding: 4px 8px 4px 2px; border-radius: 8px; flex: 1; min-width: 0; }
  .tree-check:has(input:disabled) { cursor: default; opacity: 0.7; }
  .tree-check input { width: 18px; height: 18px; accent-color: var(--primary); flex: none; }
  .tree-name { font-size: 16px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tree-note { margin: 6px 8px; display: flex; align-items: center; gap: 8px; }
</style>
