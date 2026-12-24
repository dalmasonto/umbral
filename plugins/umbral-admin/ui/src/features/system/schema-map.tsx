import { useState, type ReactNode } from "react";
import { TextLink } from "@/components/entity-link";
import { Icon } from "@/components/icon";
import { copyText } from "@/lib/clipboard";
import type { SchemaModel, SchemaTarget, SqlBackend } from "@/lib/api-types";
import { cn } from "@/lib/utils";
import { rustText, splitTarget, sqlColumnLines, sqlText, tsText } from "@/features/system/schema-text";

const BACKEND_LABEL: Record<SqlBackend, string> = { postgres: "PostgreSQL", sqlite: "SQLite" };
const KEY_LABEL = { primary: "Primary key", unique: "Unique", foreign: "Foreign key" } as const;

// From lg the three texts sit side by side, Rust widest so an attribute line never breaks in the middle; below that a
// row's three cells stack, each under a small label, so the mapping still reads on a phone.
const RUST = "lg:col-span-5";
const SQL = "lg:col-span-4";
const TS = "lg:col-span-3";
// The heading row is only drawn from lg, so it uses the plain spans. Written out in full: Tailwind emits only the class
// names that appear literally in the source, so a span derived at runtime (`RUST.replace("lg:", "")`) would not exist.
const HEAD_RUST = "col-span-5";
const HEAD_SQL = "col-span-4";
const HEAD_TS = "col-span-3";
const CODE = "block whitespace-pre-wrap break-words font-mono text-xs leading-5 text-foreground";
const LABEL = "mb-0.5 block font-sans text-xs text-muted-foreground lg:hidden";

function CopyButton({ what, text }: { what: string; text: string }) {
  return (
    <button
      type="button"
      aria-label={`Copy the ${what}`}
      title="Copy"
      onClick={() => void copyText(text)}
      className="inline-flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
    >
      <Icon name="copy" className="size-3.5" />
    </button>
  );
}

function Row({ rust, sql, ts, className }: { rust: ReactNode; sql: ReactNode; ts: ReactNode; className?: string }) {
  const cell = (span: string, label: string, body: ReactNode) => (
    <div className={cn("min-w-0", span)}>
      <span className={LABEL}>{label}</span>
      {body}
    </div>
  );
  return (
    <div className={cn("grid grid-cols-1 gap-x-6 gap-y-2 border-t border-border px-4 py-2 lg:grid-cols-12", className)}>
      {cell(RUST, "Rust", rust)}
      {cell(SQL, "SQL", sql)}
      {cell(TS, "TypeScript", ts)}
    </div>
  );
}

/** A model named in the schema opens that model on this screen. */
export function SchemaModelLink({ target, href, children }: { target: SchemaTarget; href: (table: string) => string; children?: ReactNode }) {
  return (
    <TextLink to={href(target.table)} className="text-foreground">
      {children ?? target.label}
    </TextLink>
  );
}

function RustType({ type, target, href }: { type: string; target: SchemaTarget | null; href: (table: string) => string }) {
  const parts = target ? splitTarget(type) : null;
  if (!target || !parts) return <>{type}</>;
  return (
    <>
      {parts[0]}
      <SchemaModelLink target={target} href={href}>
        {parts[1]}
      </SchemaModelLink>
      {parts[2]}
    </>
  );
}

/**
 * One model as three texts at once, one row per field: the Rust struct umbral sees, the CREATE TABLE the migration
 * engine runs, the TypeScript type typegen writes. Reading across a row is the type mapping; reading down a column is
 * code you could copy. Then the same fields as facts (Columns) and the model's keys and constraints.
 */
export function SchemaMap({ schema, href }: { schema: SchemaModel; href: (table: string) => string }) {
  const [backend, setBackend] = useState<SqlBackend>(schema.active_backend);
  const lines = sqlColumnLines(schema, backend);
  // Said in words, so which dialect is on screen is never told by colour alone.
  const usedHere = backend === schema.active_backend ? "Used by this app" : "For comparison";
  const statement = sqlText(schema, backend);
  // Why there is no CREATE TABLE on this database: a view is its SELECT; otherwise the database cannot store a column.
  const noTable = schema.model.view ? "A view: its columns come from its SELECT, not a CREATE TABLE." : `${BACKEND_LABEL[backend]} cannot create this table as declared.`;

  const toggle = (
    <div role="group" aria-label="Database" className="inline-flex h-7 shrink-0 items-center rounded-md border border-input bg-background p-0.5">
      {schema.backends.map((b) => (
        <button
          key={b}
          type="button"
          aria-pressed={backend === b}
          onClick={() => setBackend(b)}
          className={cn("h-6 rounded px-2 font-sans text-xs", backend === b ? "bg-muted font-medium text-foreground" : "text-muted-foreground hover:text-foreground")}
        >
          {BACKEND_LABEL[b]}
        </button>
      ))}
    </div>
  );
  const head = (span: string, title: string, sub: string, tools: ReactNode) => (
    <div className={cn("flex min-w-0 items-center gap-2", span)}>
      <div className="min-w-0 flex-1">
        <div className="truncate text-sm font-medium text-foreground">{title}</div>
        <div className="truncate text-xs text-muted-foreground">{sub}</div>
      </div>
      {tools}
    </div>
  );
  const muted = (text: string) => <span className="text-muted-foreground">{text}</span>;

  return (
    <div className="space-y-6">
      <section aria-label="Type mapping" className="rounded-lg border border-border bg-card">
        <div className="hidden grid-cols-12 gap-x-6 px-4 py-3 lg:grid">
          {head(HEAD_RUST, "Rust", "The model as umbral sees it", <CopyButton what="Rust struct" text={rustText(schema)} />)}
          {head(
            HEAD_SQL,
            "SQL",
            usedHere,
            <>
              {toggle}
              {statement && <CopyButton what="CREATE TABLE statement" text={statement} />}
            </>,
          )}
          {head(HEAD_TS, "TypeScript", "What typegen writes", <CopyButton what="TypeScript type" text={tsText(schema)} />)}
        </div>
        <div className="flex items-center justify-between gap-3 px-4 py-3 lg:hidden">
          <div className="min-w-0">
            <div className="text-sm font-medium text-foreground">Rust, SQL and TypeScript</div>
            <div className="text-xs text-muted-foreground">{usedHere}</div>
          </div>
          {toggle}
        </div>

        <Row
          className="items-end"
          rust={<code className={CODE}>{schema.open.rust.map((line, i) => (i === schema.open.rust.length - 1 ? line : muted(`${line}\n`)))}</code>}
          sql={schema.open.sql?.[backend] ? <code className={CODE}>{schema.open.sql[backend]}</code> : <code className={cn(CODE, "text-muted-foreground")}>-- {noTable}</code>}
          ts={<code className={CODE}>{schema.open.ts}</code>}
        />
        {schema.fields.map((field) => (
          <Row
            key={field.name}
            className="hover:bg-muted/50"
            rust={
              <code className={cn(CODE, "lg:pl-4")}>
                {field.rust.attrs.map((a) => muted(`${a}\n`))}
                {muted("pub")} <span className="font-medium">{field.name}</span>: <RustType type={field.rust.type} target={field.rust.target} href={href} />,
              </code>
            }
            sql={
              lines.has(field.name) ? (
                <code className={cn(CODE, "lg:pl-4")}>{lines.get(field.name)}</code>
              ) : (
                <code className={cn(CODE, "text-muted-foreground lg:pl-4")}>-- {field.sql_note ?? "no column"}</code>
              )
            }
            ts={
              <code className={cn(CODE, "lg:pl-4")}>
                <span className="font-medium">{field.name}</span>: {field.ts};
              </code>
            }
          />
        ))}
        <Row
          rust={<code className={CODE}>{schema.close.rust}</code>}
          sql={<code className={CODE}>{schema.close.sql?.[backend] ?? ""}</code>}
          ts={<code className={CODE}>{schema.close.ts}</code>}
        />
        <p className="border-t border-border px-4 py-2.5 text-xs text-muted-foreground">
          Rendered from the model registry and the migration engine, not copied from your source file. The SQL is what migrate runs. Comments, other derives and methods are not shown.
          {schema.model.hidden_columns > 0 &&
            ` ${schema.model.hidden_columns} secret or private ${schema.model.hidden_columns === 1 ? "column is" : "columns are"} left out, so the statement is not the whole table.`}
        </p>
      </section>

      <section aria-labelledby="schema-columns" className="space-y-3">
        <h2 id="schema-columns" className="text-sm font-medium text-foreground">
          Columns <span className="font-normal tabular-nums text-muted-foreground">{schema.fields.length}</span>
        </h2>
        {/* `relative`: the sr-only labels in the cells are absolutely positioned, and without an anchor here they size the
            page instead of this box, so a phone scrolled the whole screen sideways. */}
        <div className="relative overflow-x-auto rounded-lg border border-border bg-card">
          <table className="w-full text-left text-sm">
            <caption className="sr-only">Columns of {schema.model.label}</caption>
            <thead className="bg-muted/40 text-xs font-medium text-muted-foreground">
              <tr>
                {["Column", "Rust type", `${BACKEND_LABEL[backend]} type`, "Can be empty", "Key", "Default", "Notes"].map((title, i) => (
                  <th
                    key={title}
                    scope="col"
                    className={cn(
                      "h-9 whitespace-nowrap px-3 font-medium",
                      // The column name stays put when the table scrolls sideways; its heading needs an opaque card
                      // under the row's tint, or the scrolled cells would show through.
                      i === 0 && "sticky left-0 z-10 bg-card before:absolute before:inset-0 before:-z-10 before:bg-muted/40 before:content-['']",
                    )}
                  >
                    {title}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {schema.fields.map((field) => (
                <tr key={field.name} className="border-t border-border align-top">
                  <td className="sticky left-0 z-10 bg-card px-3 py-2 font-mono text-xs font-medium text-foreground">{field.name}</td>
                  {/* Real type names are long (`timestamp_with_timezone_text`, `Option<ForeignKey<Address>>`): they break between
                      their parts, never inside a word, and only when the table would not fit otherwise (see Notes below). */}
                  <td className="px-3 py-2 font-mono text-xs text-foreground">
                    <TypeName text={field.rust.type} />
                  </td>
                  <td className="px-3 py-2 font-mono text-xs text-foreground">
                    {field.sql_type?.[backend] ? <TypeName text={field.sql_type[backend]} /> : <Dash title="No column" />}
                  </td>
                  <td className="px-3 py-2">
                    {field.nullable ? (
                      <>
                        <Icon name="check" className="size-4 text-foreground" />
                        <span className="sr-only">Yes</span>
                      </>
                    ) : (
                      <>
                        <Icon name="minus" className="size-4 text-muted-foreground" />
                        <span className="sr-only">No</span>
                      </>
                    )}
                  </td>
                  <td className="whitespace-nowrap px-3 py-2 text-foreground">{field.key ? KEY_LABEL[field.key] : <Dash title="No key" />}</td>
                  <td className="whitespace-nowrap px-3 py-2 text-foreground">
                    {field.default === null ? <Dash title="No default" /> : /^[a-z0-9]+$/.test(field.default) ? <span className="font-mono text-xs">{field.default}</span> : field.default}
                  </td>
                  {/* `w-0 min-w-full`: the note claims its 12rem and no more when the table is sized, so the type names
                      break only when the table would not fit otherwise (Designer's measurements, #18778). */}
                  <td className="min-w-48 px-3 py-2 text-muted-foreground">
                    <div className="w-0 min-w-full">{field.notes.join(". ")}</div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      <section aria-labelledby="schema-constraints" className="space-y-3">
        <h2 id="schema-constraints" className="text-sm font-medium text-foreground">
          Keys and constraints <span className="font-normal tabular-nums text-muted-foreground">{schema.constraints.length}</span>
        </h2>
        {schema.constraints.length === 0 ? (
          <p className="rounded-lg border border-border bg-card px-4 py-3 text-sm text-muted-foreground">This model declares no keys or constraints beyond its columns.</p>
        ) : (
          <ul aria-label={`Keys and constraints of ${schema.model.label}`} className="divide-y divide-border rounded-lg border border-border bg-card text-sm">
            {schema.constraints.map((c) => (
              <li key={`${c.kind}:${c.column}`} className="flex flex-wrap items-center justify-between gap-x-6 gap-y-1 px-4 py-2">
                <span className="font-mono text-xs text-foreground">{c.column}</span>
                <span className="text-muted-foreground">
                  {c.detail}
                  {c.target && (
                    <>
                      {" "}
                      <SchemaModelLink target={c.target} href={href} />
                    </>
                  )}
                </span>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}

/**
 * A type name with break opportunities only between its parts: after `<`, `_`, `,` and `::`, never inside a word
 * (`timestamp_with_timezone_text`, `Option<ForeignKey<Address>>`). Designer's S3 rule (#18778).
 */
function TypeName({ text }: { text: string }) {
  const parts = text.split(/(?<=[<_,]|::)/);
  return (
    <>
      {parts.map((part, i) => (
        <span key={i}>
          {i > 0 && <wbr />}
          {part}
        </span>
      ))}
    </>
  );
}

function Dash({ title }: { title: string }) {
  return (
    <span className="text-muted-foreground" title={title}>
      —<span className="sr-only">{title}</span>
    </span>
  );
}
