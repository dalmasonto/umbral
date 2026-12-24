import { useQueries } from "@tanstack/react-query";
import { useSearchParams } from "react-router";
import { editableFields, type FormValues } from "@/features/records/form-state";
import { recordKeys } from "@/features/records/api";
import { useApi } from "@/app/services";
import { isApiError } from "@/lib/api";
import type { ModelSchema, RelationResolved, SchemaField } from "@/lib/api-types";
import { parseListParams } from "@/features/models/list-params";

/**
 * A list that is filtered by exactly one value of a link column (the child rows of one record: `?filter_product[]=7`) opens "New" with that value
 * already chosen: the new row belongs to the record the list is about. These are the link columns of the form that the address names once, with the
 * id it names. Two values, or none, name nothing; a column the form does not offer on a new record is never filled in behind the person's back.
 */
export function prefillSources(schema: ModelSchema, search: URLSearchParams): Array<{ field: SchemaField; id: string }> {
  const { filters } = parseListParams(search);
  return editableFields(schema, "create").flatMap((field) => {
    const values = filters[field.name];
    return field.kind === "fk" && field.relation && values?.length === 1 ? [{ field, id: values[0]! }] : [];
  });
}

const INTEGER_TYPES = new Set(["integer", "bigint", "smallint", "int", "int4", "int8"]);
/** The id the address names, as the column holds it: a number for an integer key (the form sends this as it is), the text for any other. */
const asKey = (field: SchemaField, id: string): string | number => (INTEGER_TYPES.has(field.type) && /^-?\d+$/.test(id) ? Number(id) : id);

/**
 * The link columns of a new record that start filled in, once their names are known. The label of the chosen record comes from the same answer the
 * list's own filter chip read (the same query key, so it is already there), and a form is not drawn before it has it: drawn without a name, the field
 * would read "Restricted". A viewer who may not see the related model (a refusal) still gets the value, and the field says "Restricted", which is true; an
 * id with no row, or an answer that failed for another reason, fills nothing in.
 */
export function useCreatePrefill(schema: ModelSchema, enabled: boolean): { ready: boolean; values: FormValues } {
  const api = useApi();
  const [search] = useSearchParams();
  const sources = enabled ? prefillSources(schema, search) : [];
  const answers = useQueries({
    queries: sources.map(({ field, id }) => ({
      queryKey: recordKeys.resolved(schema.table, field.name, [id]),
      queryFn: () => api.get<RelationResolved>(`/models/${encodeURIComponent(schema.table)}/${encodeURIComponent(field.name)}/options/resolve`, { "ids[]": [id] }),
      staleTime: 30_000,
      retry: false,
    })),
  });
  if (answers.some((answer) => answer.isPending)) return { ready: false, values: {} };
  const values: FormValues = {};
  sources.forEach(({ field, id }, index) => {
    const answer = answers[index]!;
    const table = field.relation!.table;
    if (answer.isSuccess) {
      const found = answer.data.items.find((item) => String(item.value) === id);
      if (found) values[field.name] = { id: found.value, table, label: found.label };
    } else if (isApiError(answer.error) && answer.error.status === 403) {
      values[field.name] = { id: asKey(field, id), table, label: null };
    }
  });
  return { ready: true, values };
}
