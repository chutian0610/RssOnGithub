export function escapeHtml(value: unknown): string {
  return String(value)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;');
}

export function removeDuplicateTitleHeading(contentHtml: string, title: string): string {
  contentHtml = contentHtml.replaceAll(/<a\b[^>]*>\s*<\/a>/gi, '');
  const heading = /<h1\b[^>]*>([\s\S]*?)<\/h1>/i.exec(contentHtml);
  if (!heading) return contentHtml;

  const decodeEntities = (value: string) => value
    .replaceAll(/&#(\d+);/g, (_, code: string) => String.fromCodePoint(Number(code)))
    .replaceAll('&amp;', '&')
    .replaceAll('&lt;', '<')
    .replaceAll('&gt;', '>')
    .replaceAll('&quot;', '"')
    .replaceAll('&#39;', "'");
  const normalize = (value: string) => decodeEntities(value.replace(/<[^>]*>/g, ''))
    .toLowerCase()
    .replace(/[\s\p{P}\p{S}]/gu, '');
  const headingTitle = normalize(heading[1]);
  const entryTitle = normalize(title);
  const titleMatches =
    headingTitle === entryTitle ||
    headingTitle.includes(entryTitle) ||
    entryTitle.includes(headingTitle);
  if (!entryTitle || !titleMatches) {
    return contentHtml;
  }

  return contentHtml.slice(0, heading.index) + contentHtml.slice(heading.index + heading[0].length);
}
