import type { SchemaModel, SqlBackend } from "@/lib/api-types";

/**
 * The three texts of a model, assembled as the Copy buttons copy them. The server sends each field's piece without a
 * separator, so the separators are decided here, once: Rust and TypeScript end every field with their own `,` / `;`, and
 * SQL puts a comma BETWEEN the columns a database has (none after the last). The engine writes no table-level line inside
 * the parentheses (a composite unique is an index after the table), so `close.sql` (`);` and the statements after the
 * table) is drawn verbatim.
 */
export function rustText(m: SchemaModel): string {
  const fields = m.fields.flatMap((f) => [...f.rust.attrs.map((a) => `    ${a}`), `    pub ${f.name}: ${f.rust.type},`]);
  return [...m.open.rust, ...fields, m.close.rust].join("\n");
}

export function tsText(m: SchemaModel): string {
  return [m.open.ts, ...m.fields.map((f) => `  ${f.name}: ${f.ts};`), m.close.ts].join("\n");
}

/** The column definitions one database has, in order. */
function columnsOf(m: SchemaModel, backend: SqlBackend): Array<[string, string]> {
  return m.fields.flatMap((f) => {
    const sql = f.sql?.[backend];
    return sql ? [[f.name, sql] as [string, string]] : [];
  });
}

/** Each column line with the comma it needs, keyed by field, for drawing one per row. */
export function sqlColumnLines(m: SchemaModel, backend: SqlBackend): Map<string, string> {
  const columns = columnsOf(m, backend);
  return new Map(columns.map(([name, sql], i) => [name, `${sql}${i < columns.length - 1 ? "," : ""}`]));
}

/** Every statement `migrate` runs for this table on one database, or null when it creates none there (a view). */
export function sqlText(m: SchemaModel, backend: SqlBackend): string | null {
  const open = m.open.sql?.[backend];
  const close = m.close.sql?.[backend];
  if (!open || !close) return null;
  const body = columnsOf(m, backend)
    .map(([, sql]) => `  ${sql}`)
    .join(",\n");
  return [open, body, close].join("\n");
}

/**
 * Split a Rust type around the model it names (the innermost type argument), so the name can be a link:
 * `Option<ForeignKey<Account>>` -> ["Option<ForeignKey<", "Account", ">>"].
 */
export function splitTarget(type: string): [string, string, string] | null {
  const close = type.indexOf(">");
  const open = type.lastIndexOf("<", close);
  if (close < 0 || open < 0 || close <= open + 1) return null;
  return [type.slice(0, open + 1), type.slice(open + 1, close), type.slice(close)];
}
