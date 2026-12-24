import { useMemo, type ReactNode } from "react";
import { useNavigate, useParams, useSearchParams } from "react-router";
import { QueryBoundary } from "@/components/query-boundary";
import { NotFoundPage } from "@/features/not-found/not-found-page";
import { usePageName } from "@/app/page-name";
import { useModelSchema } from "@/features/models/api";
import { useRecord } from "@/features/records/api";
import type { RecordNav } from "@/features/records/record-nav";
import { RecordSurface } from "@/features/records/record-surface";
import type { ModelSchema } from "@/lib/api-types";
import { paths } from "@/lib/links";

const Heading = ({ children }: { children: ReactNode }) => <h1 className="truncate text-xl font-semibold tracking-tight">{children}</h1>;
const Description = ({ children }: { children: ReactNode }) => <p className="truncate text-sm text-muted-foreground">{children}</p>;

/**
 * A record as a full page: the deep link, and where "Open full page" in the Sheet leads. It is the same surface as the
 * Sheet (preview, edit, the same fields and the same guard), without the list behind it; `?mode=edit` picks edit.
 */
export function RecordPage() {
  const { table = "", id = "" } = useParams();
  const schema = useModelSchema(table);
  return <QueryBoundary query={schema} notFound={<NotFoundPage />}>{(data) => <RecordPageBody key={`${table}/${id}`} schema={data} id={id} />}</QueryBoundary>;
}

function RecordPageBody({ schema, id }: { schema: ModelSchema; id: string }) {
  const navigate = useNavigate();
  const [search] = useSearchParams();
  const mode = search.get("mode") === "edit" ? "edit" : search.get("mode") === "history" ? "history" : "preview";
  const table = schema.table;
  // The tab names the record the way its heading does, once it has loaded (the route only knows "#5"). The surface reads the same
  // query, so this costs no request.
  const doc = useRecord(table, id).data;
  usePageName({ title: doc && "record" in doc ? doc.label : undefined });
  const nav = useMemo<RecordNav>(
    () => ({
      toPreview: (to) => void navigate(paths.recordPage(table, to)),
      toEdit: (to) => void navigate(`${paths.recordPage(table, to)}?mode=edit`),
      toHistory: (to) => void navigate(`${paths.recordPage(table, to)}?mode=history`),
      toCreate: () => void navigate(paths.create(table)),
      close: () => void navigate(paths.model(table)),
      deleted: () => void navigate(paths.model(table)),
    }),
    [navigate, table],
  );

  return (
    <div className="flex min-h-[calc(100svh-10rem)] flex-col overflow-hidden rounded-lg border border-border bg-card">
      <RecordSurface schema={schema} mode={mode} id={id} nav={nav} fullPageLink={false} Heading={Heading} Description={Description} />
    </div>
  );
}
