import type { ReactNode } from "react";

/**
 * How one column of one table is drawn when the server's schema cannot say it yet.
 *
 * The Media files table (the Storage plugin's own ledger) keeps WHO uploaded a file in `owner`, as the uploading user's primary key in a text
 * column. Drawn as it is, "1" is not a name and not a link; the design (Designer #19012, Builder #19027) says "User 1" (the word, then the id as
 * stored) and "No owner" in muted text for a file nobody owns (a public one). There is no lookup behind it: the table has no record column, and
 * the column carries nothing that tells the SPA it holds a user.
 *
 * TODO(gaps8 #129): this is a table and column NAME rule, which the SPA otherwise never writes. The proper fix is the documented attribute
 * #129 files ("this text column holds another model's key"), sent in the schema so the cell can link to the user and the rule goes away. It lives in
 * `umbral-storage` and `umbral-admin`'s schema payload; until it lands, this is the one narrow place that knows.
 */
export function columnOverride(table: string, column: string, value: unknown): ReactNode | null {
  if (table === "media_file" && column === "owner") {
    if (value === null || value === undefined || value === "") return <span className="text-muted-foreground">No owner</span>;
    return <>User {String(value)}</>;
  }
  return null;
}
