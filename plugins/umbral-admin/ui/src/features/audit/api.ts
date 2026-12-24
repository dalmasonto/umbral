import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useApi } from "@/app/services";
import type { AuditEntry, AuditList } from "@/lib/api-types";
import { toAuditQuery, type AuditParams } from "@/features/audit/audit-params";

export const auditKeys = {
  list: (params: AuditParams) => ["audit", "list", params.filters, params.range, params.search, params.page, params.pageSize] as const,
  entry: (id: string) => ["audit", "entry", id] as const,
};

/** One page of the audit log, the previous page staying on screen while the next loads. */
export function useAuditList(params: AuditParams) {
  const api = useApi();
  return useQuery({
    queryKey: auditKeys.list(params),
    queryFn: () => api.get<AuditList>("/audit", toAuditQuery(params)),
    placeholderData: keepPreviousData,
  });
}

/** One entry with its field-level changes. A missing id and an entry the viewer may not see are both a 404. */
export function useAuditEntry(id: string | null) {
  const api = useApi();
  return useQuery({
    queryKey: auditKeys.entry(id ?? ""),
    queryFn: () => api.get<AuditEntry>(`/audit/${encodeURIComponent(id ?? "")}`),
    enabled: id !== null,
  });
}
