import type { SiteModelEntry } from './source';
import { escapeHtml } from './html';

interface SiteAction {
  label: string;
  href: string;
  external?: boolean;
  download?: string;
}

const baseUrl = import.meta.env.BASE_URL.replace(/\/$/, '');

export function siteHref(href: string): string {
  if (href.startsWith('http://') || href.startsWith('https://')) {
    return href;
  }
  return `${baseUrl}/${href.replace(/^\//, '')}`;
}

export function displayDate(value: string): string {
  const [year, month, day] = value.split('-').map(Number);
  return `${year}年${month}月${day}日`;
}

export function pageHeader(options: {
  title: string;
  description?: string;
  count?: number;
  countLabel?: string;
  headingId?: string;
  actions?: SiteAction[];
}): string {
  const {
    title,
    description,
    count,
    countLabel = '篇',
    headingId,
    actions = [],
  } = options;
  const summary = [
    description ? escapeHtml(description) : '',
    count === undefined ? '' : `${count} ${escapeHtml(countLabel)}`,
  ].filter(Boolean);

  return `
    <header class="page-header"${headingId ? ` id="${escapeHtml(headingId)}-header"` : ''}>
      <div class="page-heading">
        <h1${headingId ? ` id="${escapeHtml(headingId)}"` : ''}>${escapeHtml(title)}</h1>
        ${summary.length ? `<p class="page-summary">${summary.join('<span class="summary-separator" aria-hidden="true"></span>')}</p>` : ''}
      </div>
      ${actions.length ? `
        <div class="page-actions">
          ${actions.map((action) => `
            <a
              class="action${action.external ? ' primary' : ''}"
              href="${escapeHtml(siteHref(action.href))}"
              ${action.external ? 'rel="noopener noreferrer"' : ''}
              ${action.download ? `download="${escapeHtml(action.download)}"` : ''}
            >${escapeHtml(action.label)}</a>
          `).join('')}
        </div>
      ` : ''}
    </header>
  `;
}
export function readingEntry(
  entry: SiteModelEntry,
  sourceTitle: string,
  options: { showSource?: boolean; showDate?: boolean; showSummary?: boolean } = {},
): string {
  const { showSource = true, showDate = true, showSummary = true } = options;
  const href = siteHref(`entries/${entry.source_id}/${entry.entry_id}.html`);
  const meta = [
    showSource ? `<span>${escapeHtml(sourceTitle)}</span>` : '',
    showDate ? `<time datetime="${escapeHtml(entry.archive_date)}">${escapeHtml(entry.archive_date)}</time>` : '',
  ].filter(Boolean);

  return `
    <article class="reading-entry">
      ${meta.length ? `<p class="reading-meta">${meta.join('<span class="summary-separator" aria-hidden="true"></span>')}</p>` : ''}
      <h2><a href="${escapeHtml(href)}">${escapeHtml(entry.title)}</a></h2>
      ${showSummary && entry.summary_html ? `<div class="reading-summary">${entry.summary_html}</div>` : ''}
    </article>
  `;
}
