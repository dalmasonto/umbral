import type { SchemaModel, SqlBackend } from "@/lib/api-types";

/**
 * The three texts of a model, assembled as the Copy buttons copy them. The server sends each field's piece without a
 * separator, so the separators are decided here, once: Rust and TypeScript end every field with their own `,` / `;`, and
 * SQL puts a comma BETWEEN columns (none after the last), then any table-level lines the engine adds, then `);`.
 */
export function rustText(m: SchemaModel): string {
  const fields = m.fields.flatMap((f) => [...f.rust.attrs.map((a) => `    ${a}`), `    pub ${f.name}: ${f.rust.type},`]);
  return [...m.open.rust, ...fields, m.close.rust].join("\n");
}

export function tsText(m: SchemaModel): string {
  return [m.open.ts, ...m.fields.map((f) => `  ${f.name}: ${f.ts};`), m.close.ts].join("\n");
}

/** Table-level lines (a composite unique) the engine puts after the columns, and the closing `);`. */
function closeParts(m: SchemaModel, backend: SqlBackend): { tableLines: string[]; end: string } {
  const lines = m.close.sql[backend].split("\n");
  return { tableLines: lines.slice(0, -1), end: lines[lines.length - 1] ?? ");" };
}

/** The column lines of a CREATE TABLE in order, each with the comma it needs, for drawing one per row. */
export function sqlColumnLines(m: SchemaModel, backend: SqlBackend): Map<string, string> {
  const columns = m.fields.filter((f) => f.sql);
  const more = closeParts(m, backend).tableLines.length > 0;
  return new Map(columns.map((f, i) => [f.name, `${f.sql![backend]}${i < columns.length - 1 || more ? "," : ""}`]));
}

/** The CREATE TABLE statement for one database: exactly what `migrate` runs. */
export function sqlText(m: SchemaModel, backend: SqlBackend): string {
  const { tableLines, end } = closeParts(m, backend);
  const columns = m.fields.flatMap((f) => (f.sql ? [f.sql[backend]] : []));
  const body = [...columns, ...tableLines].map((line) => `  ${line}`).join(",\n");
  return [m.open.sql[backend], body, end].join("\n");
}

/** Split a Rust type around the model it names, so the name can be a link: `ForeignKey<Account>` -> ["ForeignKey<", "Account", ">"]. */
export function splitTarget(type: string): [string, string, string] | null {
  const open = type.indexOf("<");
  const close = type.lastIndexOf(">");
  if (open < 0 || close <= open + 1) return null;
  return [type.slice(0, open + 1), type.slice(open + 1, close), type.slice(close)];
}
