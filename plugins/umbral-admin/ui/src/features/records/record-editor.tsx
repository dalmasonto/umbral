import { useEffect, useId, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
import { Icon } from "@/components/icon";
import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { useSaveRecord } from "@/features/records/api";
import { DiscardDialog } from "@/features/records/discard-dialog";
import { toApiValue, type FormValue } from "@/features/records/field-codecs";
import { buildPayload, changedFields, editableFields, hasRefusedFile, initialValues, sortServerErrors, type FormValues, type ServerErrors } from "@/features/records/form-state";
import { firstNeedingAttention } from "@/features/records/focus-attention";
import { passwordNotice } from "@/features/records/password-notice";
import type { RecordNav } from "@/features/records/record-nav";
import { InlineEditor } from "@/features/records/inlines/inline-editor";
import { buildInlinePayload, initialInlines, inlinesChanged, sortInlineErrors, type InlineErrors, type InlineValues } from "@/features/records/inlines/inline-state";
import { RecordForm } from "@/features/records/record-form";
import { useLeaveGuard } from "@/features/records/use-leave-guard";
import { useRecordActions } from "@/features/records/use-record-actions";
import { isApiError } from "@/lib/api";
import { isFullRecord, type ModelSchema, type RecordDoc, type RecordWriteAnswer } from "@/lib/api-types";
import { inProse } from "@/lib/text";

const NO_ERRORS: ServerErrors = { byField: {}, general: [] };

type After = "view" | "stay" | "another";

interface Props {
  schema: ModelSchema;
  /** The saved record, or `null` to create a new one. */
  doc: RecordDoc | null;
  nav: RecordNav;
  /** For a new record: the columns it starts filled in (a list filtered by one value of a link column). */
  prefill?: FormValues;
}

/** "3 fields", "1 field and its child rows", "its child rows": what an edit touched, for the question about throwing it away. */
const describeChanges = (fields: number, childRows: boolean) =>
  [fields > 0 && `${fields} ${fields === 1 ? "field" : "fields"}`, childRows && "its child rows"].filter(Boolean).join(" and ");

function baselineFor(schema: ModelSchema, doc: RecordDoc | null, prefill?: FormValues) {
  const specs = (doc ? (doc.inlines ?? []) : (schema.inlines ?? [])).filter((spec) => spec.perms.add || spec.perms.change || spec.perms.delete || (spec.rows?.length ?? 0) > 0);
  return { values: initialValues(schema, doc, prefill), specs, inline: initialInlines(specs) };
}

const idOf = (answer: RecordWriteAnswer) => String(isFullRecord(answer) ? answer.record[answer.pk] : answer.id);

/**
 * Editing a record, or creating one. It keeps the unsaved values, knows whether they differ from what is saved
 * (which arms the leave guard, the "Unsaved changes" mark and Save), sends only what changed, and puts the server's
 * validation errors under the fields they belong to. Rendered as a scrolling body and a sticky footer.
 */
export function RecordEditor({ schema, doc, nav, prefill }: Props) {
  const creating = doc === null;
  const formId = useId();
  const fields = useMemo(() => editableFields(schema, creating ? "create" : "edit"), [schema, creating]);
  const [errors, setErrors] = useState<ServerErrors>(NO_ERRORS);
  const save = useSaveRecord(schema.table);
  // After a save is refused, focus goes to the first field that needs attention: the person pressed Create or Save, and the summary is
  // announced, but nobody should have to tab back up the whole form to find what it was about. The count is the signal (it changes on every
  // refusal, so a second one in a row fires again), and the effect runs after the errors are drawn, when the fields are marked.
  const body = useRef<HTMLDivElement>(null);
  const [refusals, setRefusals] = useState(0);
  useEffect(() => {
    if (refusals > 0 && body.current) firstNeedingAttention(body.current)?.focus();
  }, [refusals]);

  // The form's baseline: what it opened with, then what its own last save answered. It does NOT follow the record
  // being read again (the window regaining focus, a reconnect): that must never throw away what is being typed, and
  // what is sent is only the fields that differ from this baseline, so a change someone else made in the meantime is
  // never written back as a stale copy. Child rows are edited with the record; a new record's descriptors come with
  // the schema, without rows.
  const [baseline, setBaseline] = useState(() => baselineFor(schema, doc, prefill));
  const { values: initial, specs, inline: initialInline } = baseline;
  const [values, setValues] = useState<FormValues>(initial);
  const [inlines, setInlines] = useState<InlineValues>(initialInline);
  const [inlineErrors, setInlineErrors] = useState<InlineErrors["byRow"]>({});
  // Bumped when a save rebases the form, so every control starts again from the saved values (and a field that keeps
  // its own state, such as a password's "open" row, closes).
  const [formVersion, setFormVersion] = useState(0);
  const rebase = (saved: RecordDoc) => {
    const next = baselineFor(schema, saved);
    setBaseline(next);
    setValues(next.values);
    setInlines(next.inline);
    setInlineErrors({});
    setFormVersion((version) => version + 1);
  };

  const dirty = changedFields(fields, initial, values).length > 0 || inlinesChanged(specs, initialInline, inlines);
  // JSON that does not parse cannot be saved: the field says where it stops (its own live line), and Save waits.
  // A chosen file that is too large or of a type the field does not accept cannot be saved either, until it is replaced or removed.
  const unparsable = fields.some((field) => field.kind === "json" && !toApiValue(field, values[field.name]).ok) || hasRefusedFile(fields, values);
  const guard = useLeaveGuard(dirty);
  // Deleting from the form leaves it: let that navigation through without the "discard changes" question.
  const recordId = doc ? String(doc.record[doc.pk]) : "";
  const actions = useRecordActions({
    schema,
    id: recordId,
    subject: doc?.label,
    onDeleted: () => {
      guard.allow();
      nav.deleted(recordId);
    },
  });
  const deleteAction = schema.actions.find((action) => action.key === "delete");
  const canDelete = !creating && !!deleteAction && doc.row_actions.includes("delete");
  const label = inProse(schema.label_singular ?? "record");

  const change = (name: string, value: FormValue) => {
    setValues((current) => ({ ...current, [name]: value }));
    // An error described the value that was there; once it is edited the message is stale, not true.
    if (errors.byField[name]) setErrors((current) => ({ ...current, byField: { ...current.byField, [name]: [] } }));
  };

  const submit = (after: After) => {
    if (unparsable) return;
    const { body, files, errors: clientErrors } = buildPayload(schema, initial, values, creating);
    const inline = buildInlinePayload(specs, initialInline, inlines);
    if (Object.keys(clientErrors).length > 0 || Object.keys(inline.errors).length > 0) {
      setErrors({ byField: clientErrors, general: [] });
      setInlineErrors(Object.fromEntries(Object.entries(inline.errors).map(([key, byField]) => [key, { byField, row: [] }])));
      setRefusals((count) => count + 1);
      return;
    }
    if (Object.keys(inline.body).length > 0) body["inlines"] = inline.body;
    const passwordNames = new Set(fields.filter((field) => field.kind === "password").map((field) => field.name));
    const sentPassword = Object.keys(body).some((key) => passwordNames.has(key));
    const sentOther = Object.keys(body).some((key) => !passwordNames.has(key));
    if (!creating && Object.keys(body).length === 0 && Object.keys(files).length === 0) {
      toast.info("Nothing to save: no field was changed.");
      return;
    }
    save.mutate(
      { id: creating ? null : String(doc.record[doc.pk]), body, files },
      {
        onSuccess: (answer) => {
          setErrors(NO_ERRORS);
          setInlineErrors({});
          // What the password change did is only known now, from the answer. A new account has no sign-ins to end, so
          // only an edit reports it. One save is one toast: the password's own sentence stands alone when it was the
          // only change and follows "Saved." when more was saved, and the toast takes the tone of its most serious
          // part, so a warning (sign-ins left alive) is never covered by a success and stays until it is dismissed.
          const headline = creating ? `Created the ${label}.` : "Saved.";
          const notice = !creating && sentPassword && answer.password ? passwordNotice(answer.password) : null;
          if (!notice) toast.success(headline);
          else {
            const message = sentOther ? `${headline} ${notice.message}` : notice.message;
            if (notice.tone === "warning") toast.warning(message, { duration: Infinity, closeButton: true });
            else toast.success(message);
          }
          const id = idOf(answer);
          if (after === "another") {
            setValues(initialValues(schema, null));
            setInlines(initialInlines((schema.inlines ?? []).filter((spec) => spec.perms.add)));
            if (!creating) nav.toCreate();
            return;
          }
          // The form is about to be replaced by the saved record: let that navigation through without asking.
          if (after === "view") {
            guard.allow();
            nav.toPreview(id);
          } else if (creating) {
            guard.allow();
            nav.toEdit(id);
          } else if (isFullRecord(answer)) {
            // "Save and continue editing": the form carries on from what the server saved.
            rebase(answer);
          }
        },
        onError: (error) => {
          if (isApiError(error) && error.code === "validation_failed") {
            const sorted = sortServerErrors(error, fields);
            const placed = sortInlineErrors(error, inline.sent);
            setErrors({ byField: sorted.byField, general: [...sorted.general, ...placed.unplaced] });
            setInlineErrors(placed.errors.byRow);
            setRefusals((count) => count + 1);
          }
          else toast.error(`Could not save: ${error instanceof Error ? error.message : String(error)}`);
        },
      },
    );
  };

  const cancel = () => (creating ? nav.close() : nav.toPreview(String(doc.record[doc.pk])));

  return (
    <>
      <div
        ref={body}
        className="scrollbar-themed min-h-0 flex-1 overflow-y-auto px-6 py-5"
        onKeyDown={(event) => {
          if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
            event.preventDefault();
            submit("view");
          }
        }}
      >
        <RecordForm key={formVersion} formId={formId} schema={schema} doc={doc} fields={fields} values={values} onChange={change} errors={errors} disabled={save.isPending} onSubmit={() => submit("view")}>
          {specs.length > 0 && (
            <div className="space-y-6">
              {specs.map((spec) => (
                <InlineEditor
                  key={spec.model}
                  spec={spec}
                  rows={inlines[spec.model] ?? []}
                  onChange={(rows) => setInlines((current) => ({ ...current, [spec.model]: rows }))}
                  errors={inlineErrors}
                  disabled={save.isPending}
                  parentId={doc ? String(doc.record[doc.pk]) : null}
                  parentLabel={label}
                />
              ))}
            </div>
          )}
        </RecordForm>
      </div>

      <footer className="flex flex-wrap items-center justify-between gap-3 border-t border-border bg-background px-6 py-3">
        <div className="flex items-center gap-3">
          {canDelete && deleteAction && (
            <Button type="button" variant="ghost" className="text-destructive hover:bg-destructive/10 hover:text-destructive" onClick={() => actions.request(deleteAction)}>
              <Icon name="trash-2" className="size-3.5" />
              {deleteAction.label}
            </Button>
          )}
          {dirty && (
            <span className="flex items-center gap-1.5 text-sm text-muted-foreground" role="status">
              <span className="size-1.5 rounded-full bg-warning" aria-hidden="true" />
              Unsaved changes
            </span>
          )}
        </div>
        <div className="flex items-center gap-2">
          <Button type="button" variant="outline" onClick={cancel}>
            Cancel
          </Button>
          <div className="inline-flex">
            <Button type="submit" form={formId} disabled={save.isPending || unparsable || (!creating && !dirty)} className="rounded-r-none">
              {save.isPending ? "Saving…" : creating ? "Create" : "Save"}
            </Button>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  type="button"
                  disabled={save.isPending || unparsable}
                  aria-label="More save options"
                  title="Save and continue editing, Save and add another"
                  className="w-8 rounded-l-none border-l border-primary-foreground/25 px-0"
                >
                  <Icon name="chevron-down" className="size-3.5" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem disabled={!creating && !dirty} onSelect={() => submit("stay")}>
                  Save and continue editing
                </DropdownMenuItem>
                {schema.perms.add && (
                  <DropdownMenuItem disabled={!creating && !dirty} onSelect={() => submit("another")}>
                    Save and add another
                  </DropdownMenuItem>
                )}
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        </div>
      </footer>

      {actions.confirmDialog}
      <DiscardDialog
        blocker={guard.blocker}
        what={
          creating
            ? `The new ${label} has not been created. What you entered is not saved.`
            : `You changed ${describeChanges(changedFields(fields, initial, values).length, inlinesChanged(specs, initialInline, inlines))} on ${doc.label}. They are not saved.`
        }
      />
    </>
  );
}
