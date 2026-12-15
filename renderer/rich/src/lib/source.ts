export interface SiteModelSource {
  id: string;
  title: string;
  url: string;
  content_enabled: boolean;
}

export interface SiteModelEntry {
  source_id: string;
  entry_id: string;
  title: string;
  url: string;
  archive_date: string;
  summary_html?: string | null;
  content_html?: string | null;
}

export interface SourceArchiveMonth {
  year: number;
  month: number;
}

export function sourceEntries(
  entries: SiteModelEntry[],
  sourceId: string,
): SiteModelEntry[] {
  return entries.filter((entry) => entry.source_id === sourceId);
}

export function sourceArchiveMonths(
  entries: SiteModelEntry[],
  sourceId: string,
): SourceArchiveMonth[] {
  const months = new Set(
    sourceEntries(entries, sourceId).map((entry) => {
      const [year, month] = entry.archive_date.split('-').map(Number);
      return `${year}-${String(month).padStart(2, '0')}`;
    }),
  );
  return [...months].map((slug) => ({
    year: Number(slug.slice(0, 4)),
    month: Number(slug.slice(5, 7)),
  }));
}

export function sourceMonthEntries(
  entries: SiteModelEntry[],
  year: number,
  month: number,
  sourceId: string,
): { date: string; entries: SiteModelEntry[] }[] {
  const monthPrefix = `${year}-${String(month).padStart(2, '0')}`;
  const entriesByDate = new Map<string, SiteModelEntry[]>();
  for (const entry of sourceEntries(entries, sourceId)) {
    if (!entry.archive_date.startsWith(monthPrefix)) {
      continue;
    }
    const date = entry.archive_date;
    entriesByDate.set(date, [...(entriesByDate.get(date) ?? []), entry]);
  }
  return [...entriesByDate].map(([date, dayEntries]) => ({
    date,
    entries: dayEntries,
  }));
}

export function sourceMonthEntryCount(
  entries: SiteModelEntry[],
  year: number,
  month: number,
  sourceId: string,
): number {
  const monthPrefix = `${year}-${String(month).padStart(2, '0')}`;
  return sourceEntries(entries, sourceId).filter((entry) =>
    entry.archive_date.startsWith(monthPrefix),
  ).length;
}
