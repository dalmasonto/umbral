import { Pagination, PaginationContent, PaginationEllipsis, PaginationItem } from "@/components/ui/pagination";
import { Button } from "@/components/ui/button";
import { Icon } from "@/components/icon";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { formatNumber } from "@/lib/format";
import { SM_UP, useMediaQuery } from "@/lib/use-media-query";

/** The page numbers to show: the first and last, and a window around the current page, with gaps as "…". */
export function pageWindow(current: number, total: number): Array<number | "…"> {
  if (total <= 7) return Array.from({ length: total }, (_, i) => i + 1);
  if (current <= 4) return [1, 2, 3, 4, 5, "…", total];
  if (current >= total - 3) return [1, "…", total - 4, total - 3, total - 2, total - 1, total];
  return [1, "…", current - 1, current, current + 1, "…", total];
}

/** The 1-based row numbers on a page, for "Showing 51–75 of 6,706". */
export function pageRange(page: number, pageSize: number, total: number): { from: number; to: number } {
  if (total === 0) return { from: 0, to: 0 };
  return { from: (page - 1) * pageSize + 1, to: Math.min(page * pageSize, total) };
}

const PAGE_SIZES = [10, 25, 50, 100, 200];

export function Pager({
  page,
  pageSize,
  total,
  totalPages,
  onPage,
  onPageSize,
  sizes: offered = PAGE_SIZES,
}: {
  page: number;
  pageSize: number;
  total: number;
  totalPages: number;
  onPage: (page: number) => void;
  onPageSize: (size: number) => void;
  /** The page sizes to offer, when the endpoint takes fewer than a list does. */
  sizes?: number[];
}) {
  const { from, to } = pageRange(page, pageSize, total);
  // The model's own page size is offered too, even when it is not one of the usual choices.
  const sizes = offered.includes(pageSize) ? offered : [...offered, pageSize].sort((a, b) => a - b);
  // The controls are always drawn, even for one page or an empty list (human, 2026-12-24): a table that grows a second
  // page must not change shape, and a person looking for "Next" should find it disabled, not missing.
  const pages = Math.max(1, totalPages);
  // Numbered buttons need room: "Previous 1 2 3 4 5 … 8 Next" is 437px, wider than a phone. Under `sm` the pager is Previous, "Page 1 of 8" and Next, which fits any page count.
  const numbered = useMediaQuery(SM_UP);
  return (
    <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border px-4 py-3 text-sm">
      <p className="text-muted-foreground" aria-live="polite">
        Showing {formatNumber(from)}–{formatNumber(to)} of {formatNumber(total)}
      </p>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <label className="flex items-center gap-2 text-muted-foreground">
          Rows per page
          <Select value={String(pageSize)} onValueChange={(value) => onPageSize(Number(value))}>
            <SelectTrigger size="sm" className="w-20" aria-label="Rows per page">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {sizes.map((size) => (
                <SelectItem key={size} value={String(size)}>
                  {size}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </label>
        <Pagination className="mx-0 w-auto">
          <PaginationContent>
            <PaginationItem>
              <Button variant="ghost" size={numbered ? "sm" : "icon"} disabled={page <= 1} onClick={() => onPage(page - 1)} aria-label="Previous page">
                <Icon name="chevron-left" className="size-4" />
                {numbered && "Previous"}
              </Button>
            </PaginationItem>
            {numbered ? (
              pageWindow(page, pages).map((entry, index) =>
                entry === "…" ? (
                  <PaginationItem key={`gap-${index}`}>
                    <PaginationEllipsis />
                  </PaginationItem>
                ) : (
                  <PaginationItem key={entry}>
                    <Button
                      variant={entry === page ? "outline" : "ghost"}
                      size="sm"
                      onClick={() => onPage(entry)}
                      aria-label={`Page ${entry}`}
                      aria-current={entry === page ? "page" : undefined}
                    >
                      {entry}
                    </Button>
                  </PaginationItem>
                ),
              )
            ) : (
              <PaginationItem>
                <span className="px-2 tabular-nums text-muted-foreground">
                  Page {formatNumber(page)} of {formatNumber(pages)}
                </span>
              </PaginationItem>
            )}
            <PaginationItem>
              <Button variant="ghost" size={numbered ? "sm" : "icon"} disabled={page >= pages} onClick={() => onPage(page + 1)} aria-label="Next page">
                {numbered && "Next"}
                <Icon name="chevron-right" className="size-4" />
              </Button>
            </PaginationItem>
          </PaginationContent>
        </Pagination>
      </div>
    </div>
  );
}
