import type { RecordRef } from "@/lib/api-types";

/** Whether a JSON value is a record the server named: `{id, table, label}` (`label: null` = viewer may not view it). */
export function isRecordRef(value: unknown): value is RecordRef {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as RecordRef).table === "string" &&
    "id" in value &&
    "label" in value
  );
}
