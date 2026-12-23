import type { ComponentProps } from "react";
import { Link } from "react-router";
import { Badge } from "@/components/ui/badge";
import { entityPath, type EntityRef } from "@/lib/links";
import { cn } from "@/lib/utils";

/**
 * The one text-link style (Designer's `admin-shell`): underlined at rest with a quiet hairline that turns to full
 * ink on hover. Colour and weight are inherited, so the rule holds under any theme and a link is never told apart
 * by colour alone.
 */
export const TEXT_LINK =
  "rounded-sm underline decoration-1 underline-offset-4 decoration-muted-foreground/50 hover:decoration-foreground focus-visible:ring-2 focus-visible:ring-ring";

interface EntityLinkProps extends Omit<ComponentProps<typeof Link>, "to"> {
  to: EntityRef;
  /** The record this names was deleted: there is nowhere to go, so say so instead of linking. */
  deleted?: boolean;
}

/**
 * The one way to show the name of a model, record or view. Every entity on screen links to where you can
 * act on it, and a plain-text entity name is a defect.
 */
export function EntityLink({ to, deleted = false, className, children, ...props }: EntityLinkProps) {
  if (deleted) {
    return (
      <span className={cn("inline-flex items-center gap-1.5 text-muted-foreground", className)} title="This record was deleted">
        <span className="line-through decoration-muted-foreground/60">{children}</span>
        <Badge variant="outline" className="font-normal">deleted</Badge>
      </span>
    );
  }
  return (
    <Link
      to={entityPath(to)}
      className={cn(TEXT_LINK, className)}
      {...props}
    >
      {children}
    </Link>
  );
}

/** A record the server named as `{table, id, label}`. */
export function RecordLink({
  record,
  deleted,
  ...props
}: Omit<EntityLinkProps, "to" | "children"> & {
  record: { table: string; id: string | number; label?: string | null };
}) {
  return (
    <EntityLink to={{ kind: "record", table: record.table, id: record.id }} deleted={deleted} {...props}>
      {record.label || `${record.table} #${record.id}`}
    </EntityLink>
  );
}

/** A plain-text link to somewhere in the app that is not a named record or model: "Open as a list", "Back to ...". */
export function TextLink({ to, className, ...props }: ComponentProps<typeof Link>) {
  return <Link to={to} className={cn(TEXT_LINK, className)} {...props} />;
}
