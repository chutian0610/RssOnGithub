export interface ArchiveDay {
  date: string;
  count: number;
  entry_refs: { source_id: string; entry_id: string }[];
}

export interface ArchiveMonth {
  month: number;
  days: ArchiveDay[];
}

export interface ArchiveYear {
  year: number;
  months: ArchiveMonth[];
}

export interface ArchiveYearPageProps {
  kind: 'year';
  archiveYear: ArchiveYear;
}

export interface ArchiveMonthPageProps {
  kind: 'month';
  archiveYear: ArchiveYear;
  archiveMonth: ArchiveMonth;
}

export type ArchivePageProps = ArchiveYearPageProps | ArchiveMonthPageProps;

export function entryCount(months: ArchiveMonth[]): number {
  return months.reduce(
    (total, month) =>
      total + month.days.reduce((sum, day) => sum + day.count, 0),
    0,
  );
}

export function monthSlug(year: number, month: number): string {
  return `${year}-${String(month).padStart(2, '0')}`;
}
