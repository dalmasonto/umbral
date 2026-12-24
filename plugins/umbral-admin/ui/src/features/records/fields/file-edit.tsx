import { useEffect, useRef, useState, type DragEvent } from "react";
import { Icon } from "@/components/icon";
import { KEEPS_ESCAPE } from "@/components/keeps-escape";
import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { StoredPicture } from "@/components/stored-picture";
import { chosenFacts, emptyHint, fileProblem, linkProblem, linkText, storedFacts, typedLinkText } from "@/features/records/fields/file-facts";
import { LinkSpans } from "@/features/records/fields/link-text";
import type { EditProps } from "@/features/records/fields/types";
import { isFileLink, isGivenLink, isInvalidFile, isPickedFile, isRemovedFile, isStoredFile } from "@/features/records/field-codecs";
import type { FileValue } from "@/lib/api-types";
import { cn } from "@/lib/utils";

/** The side of the image tile, in CSS pixels. */
const IMAGE_TILE = 56;

type Measured = { file: File; width: number; height: number } | null;

/**
 * What the browser can say about a chosen picture: its width and height, and the picture itself drawn into a canvas.
 * The picture is drawn rather than shown through a `blob:` address because the strict policy the admin runs under
 * (`default-src 'self'`) does not allow an image from a `blob:` or `data:` address. Without `createImageBitmap`, or for a
 * file the browser cannot decode, there is no picture and no size, and the tile keeps its icon.
 */
function usePreview(file: File | null, canvas: React.RefObject<HTMLCanvasElement | null>) {
  const [measured, setMeasured] = useState<Measured>(null);
  useEffect(() => {
    if (!file || !file.type.startsWith("image/") || typeof createImageBitmap !== "function") return;
    let current = true;
    createImageBitmap(file).then(
      (bitmap) => {
        const target = canvas.current;
        const context = target?.getContext("2d");
        if (current && target && context) {
          const scale = typeof devicePixelRatio === "number" ? devicePixelRatio : 1;
          const side = Math.round(IMAGE_TILE * scale);
          target.width = side;
          target.height = side;
          // Cropped to a square, as an <img> with object-fit: cover would be.
          const fit = Math.max(side / bitmap.width, side / bitmap.height);
          context.drawImage(bitmap, (side - bitmap.width * fit) / 2, (side - bitmap.height * fit) / 2, bitmap.width * fit, bitmap.height * fit);
        }
        if (current) setMeasured({ file, width: bitmap.width, height: bitmap.height });
        bitmap.close();
      },
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [file, canvas]);
  return measured && measured.file === file ? { width: measured.width, height: measured.height } : null;
}

function Tile({ image, children }: { image: boolean; children: React.ReactNode }) {
  return (
    <span className={cn("relative grid shrink-0 place-items-center overflow-hidden rounded-md bg-muted", image ? "size-14 border border-border" : "size-10")}>{children}</span>
  );
}

/** The tile of whatever a column held: a picture for a stored image, the link mark for a link, the alert mark for a value that is neither a file nor a link. */
function HeldTile({ value, image }: { value: FileValue; image: boolean }) {
  const size = image ? "size-5" : "size-4";
  if (isFileLink(value)) {
    // The admin loads nothing from other sites: a linked image is the link mark, never a picture, before or after the save.
    return (
      <Tile image={image}>
        <Icon name="link" className={cn("text-muted-foreground", size)} />
      </Tile>
    );
  }
  if (isInvalidFile(value)) {
    return (
      <Tile image={image}>
        <Icon name="circle-alert" className={cn("text-muted-foreground", size)} />
      </Tile>
    );
  }
  return (
    <Tile image={image}>
      {image && value.preview_kind === "image" ? (
        <StoredPicture src={value.thumbnail_url ?? value.url} alt="" className="size-full object-cover" fallback={<Icon name="image" className="size-5 text-muted-foreground" />} />
      ) : (
        <Icon name={image ? "image" : "file-text"} className={cn("text-muted-foreground", size)} />
      )}
    </Tile>
  );
}

/** What a removed value was called, for the struck-through line: a file's name, a link's address, a stored value as it is. */
const heldName = (value: FileValue): string => (isFileLink(value) ? linkText(value) : isInvalidFile(value) ? value.value : value.filename);

/**
 * A file or image field: one bordered row (a tile, two lines of text, and what can be done) that keeps its height in every state. A file or a link
 * is given here and sent with the record on Save, so Cancel leaves what was stored. A file that is too large or of a type the field does not accept
 * is refused the moment it is chosen, and a link that cannot be kept (its shape only: the admin never sees what it points to) the moment it is given,
 * with the reason; Save waits for the file, and the server checks both again and its sentence is shown word for word.
 *
 * A field that takes a link (`takes_link`) offers "Paste link" beside "Choose file" when it is empty, and "Replace" opens a menu of the two when it
 * holds something. A field that does not has the row of a file field: Replace opens the chooser. A link already stored in such a field is still shown
 * and can be removed. A saved value that is neither a file nor a link (written while the column was plain text) is shown as stored, muted, with
 * "Not a valid file or link.": never a link and never a picture, and saving the record without touching it leaves it alone.
 */
export function FileEdit({ field, value, onChange, id, invalid, describedBy, disabled }: EditProps) {
  const input = useRef<HTMLInputElement>(null);
  const linkBox = useRef<HTMLInputElement>(null);
  const group = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [over, setOver] = useState(false);
  // The box a link is typed into takes the place of the row's two lines while it is open (`Paste link`, `Change link`, `Replace` then `Paste a link`).
  const [pasting, setPasting] = useState(false);
  const [draft, setDraft] = useState("");
  const [draftProblem, setDraftProblem] = useState<string | null>(null);
  const image = field.kind === "image";
  const picked = isPickedFile(value) ? value : null;
  const given = isGivenLink(value) ? value : null;
  const removed = isRemovedFile(value) ? value.removed : null;
  // What the record holds, untouched: a stored file, a link, or a value that is neither.
  const held: FileValue | null = isStoredFile(value) || isFileLink(value) || isInvalidFile(value) ? value : null;
  const dimensions = usePreview(picked?.picked ?? null, canvas);
  const problem = picked?.problem ?? draftProblem;
  const problemId = `${id}-problem`;

  // What the field held before anything was given, so that removing what was given puts it back.
  const before: FileValue | null = picked ? picked.replaces : given ? given.replaces : (held ?? removed);
  const choose = (file: File) => {
    setPasting(false);
    onChange({ picked: file, replaces: before, problem: fileProblem(field, file) });
  };
  const open = () => input.current?.click();
  const accept = field.accept && field.accept.length > 0 ? field.accept.join(",") : undefined;
  const takesLink = field.takes_link;

  // The link box opens with the link that is there to be changed, and empty for a file or for a value that is neither.
  const startPasting = () => {
    setDraft(given ? given.link : isFileLink(held) ? held.url : "");
    setDraftProblem(null);
    setPasting(true);
  };
  const stopPasting = () => {
    setPasting(false);
    setDraftProblem(null);
    // The row it was opened from has changed under the focus, so the first control of the row takes it back.
    queueMicrotask(() => group.current?.querySelector<HTMLElement>("button, a")?.focus());
  };
  /** Focus the row's first button that reads one of `names` (the control that took the place of the one just used), once the row has been redrawn. */
  const focusButton = (...names: string[]) =>
    queueMicrotask(() => {
      const buttons = [...(group.current?.querySelectorAll<HTMLElement>("button") ?? [])];
      for (const name of names) {
        const found = buttons.find((button) => button.textContent?.trim() === name);
        if (found) return found.focus();
      }
    });
  const useLink = () => {
    const link = draft.trim();
    const why = linkProblem(link);
    // Nothing happens until the shape is right: the sentence says why, and the box stays open with what was typed, with the focus in it (where the fix is made).
    if (why !== null) {
      setDraftProblem(why);
      linkBox.current?.focus();
      return;
    }
    setPasting(false);
    setDraftProblem(null);
    onChange({ link, replaces: before });
    queueMicrotask(() => group.current?.querySelector<HTMLElement>("button, a")?.focus());
  };
  useEffect(() => {
    if (pasting) linkBox.current?.focus();
  }, [pasting]);

  // A file held over the row. Only a drag that carries files counts, so dragging text over the page does nothing here.
  const carriesFiles = (event: DragEvent) => !disabled && event.dataTransfer.types.includes("Files");
  const onDrag = (event: DragEvent) => {
    if (!carriesFiles(event)) return;
    event.preventDefault();
    setOver(true);
  };
  const onDrop = (event: DragEvent) => {
    if (!carriesFiles(event)) return;
    event.preventDefault();
    setOver(false);
    const file = event.dataTransfer.files[0];
    if (file) choose(file);
  };

  const empty = !picked && !given && !held && !removed;
  const frame = cn(
    "flex flex-wrap items-center gap-3 rounded-lg border bg-card p-3 transition-shadow",
    empty && !pasting ? "border-dashed" : "border-solid",
    problem !== null || invalid ? "border-destructive" : "border-input",
    over && "ring-2 ring-ring",
  );
  const ids = [describedBy, problem !== null && problemId].filter(Boolean).join(" ") || undefined;
  const actions = "flex shrink-0 items-center gap-1";
  const muted = "text-muted-foreground";

  /** Replace: a menu of the two ways in on a field that takes a link, the chooser itself on one that does not. */
  const replace = takesLink ? (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button type="button" variant="outline" size="sm" disabled={disabled}>
          Replace
          <Icon name="chevron-down" className="size-3.5 text-muted-foreground" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-44">
        <DropdownMenuItem className="h-10 gap-2 sm:h-8" onSelect={open}>
          <Icon name="upload" className="size-3.5 text-muted-foreground" />
          Choose a file
        </DropdownMenuItem>
        <DropdownMenuItem className="h-10 gap-2 sm:h-8" onSelect={startPasting}>
          <Icon name="link" className="size-3.5 text-muted-foreground" />
          Paste a link
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  ) : (
    <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={open}>
      Replace
    </Button>
  );
  // A required field cannot be cleared: the server would refuse it, so the way to do it is not offered.
  const removeHeld = (what: FileValue) =>
    !field.required && (
      <Button
        type="button"
        variant="ghost"
        size="sm"
        disabled={disabled}
        onClick={() => {
          onChange({ removed: what });
          // The button that was pressed goes with the row's other controls: Undo takes the focus, and gives it back to Remove.
          focusButton("Undo");
        }}
        className={muted}
      >
        Remove
      </Button>
    );

  return (
    <div className="space-y-1.5">
      {/* The label points at the real input, so a click on the label opens the chooser like any other file field. */}
      <input
        ref={input}
        id={id}
        type="file"
        accept={accept}
        disabled={disabled}
        tabIndex={-1}
        className="hidden"
        onChange={(event) => {
          const file = event.target.files?.[0];
          // Cleared so that choosing the same file again (after removing it) still counts as a choice.
          event.target.value = "";
          if (file) choose(file);
        }}
      />
      <div ref={group} role="group" aria-label={field.label} aria-describedby={ids} className={frame} onDragEnter={onDrag} onDragOver={onDrag} onDragLeave={(event) => !event.currentTarget.contains(event.relatedTarget as Node | null) && setOver(false)} onDrop={onDrop}>
        {pasting ? (
          <>
            <Tile image={image}>
              <Icon name="link" className={cn("text-muted-foreground", image ? "size-5" : "size-4")} />
            </Tile>
            <div className="min-w-0 flex-1 basis-48">
              <input
                ref={linkBox}
                type="url"
                aria-label="Link to the file"
                {...{ [KEEPS_ESCAPE]: "" }}
                aria-invalid={draftProblem !== null || undefined}
                value={draft}
                disabled={disabled}
                spellCheck={false}
                autoComplete="off"
                onChange={(event) => {
                  setDraft(event.target.value);
                  setDraftProblem(null);
                }}
                onKeyDown={(event) => {
                  // The row keeps the form's own Enter (submit) and Escape (close the sheet) out of the link box: they mean "use it" and "put the row back".
                  if (event.key === "Enter") {
                    event.preventDefault();
                    event.stopPropagation();
                    useLink();
                  } else if (event.key === "Escape") {
                    event.preventDefault();
                    event.stopPropagation();
                    stopPasting();
                  }
                }}
                className="h-8 w-full rounded-md border border-input bg-background px-2.5 text-sm text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-ring"
              />
            </div>
            <div className={actions}>
              <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={useLink}>
                Use link
              </Button>
              <Button type="button" variant="ghost" size="sm" disabled={disabled} onClick={stopPasting} className={muted}>
                Cancel
              </Button>
            </div>
          </>
        ) : picked ? (
          <>
            <Tile image={image}>
              <Icon name={image ? "image" : "file-text"} className={cn("text-muted-foreground", image ? "size-5" : "size-4")} />
              {image && <canvas ref={canvas} aria-hidden="true" className={cn("absolute inset-0 size-full", dimensions === null && "hidden")} />}
            </Tile>
            <div className="min-w-0 flex-1 basis-48">
              <div className="truncate text-sm text-foreground">{picked.picked.name}</div>
              <div className="text-xs text-muted-foreground">{problem === null ? `${chosenFacts(picked.picked, dimensions)}. Sent when you save.` : chosenFacts(picked.picked, dimensions)}</div>
            </div>
            <div className={actions}>
              <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={open}>
                Choose another
              </Button>
              <Button type="button" variant="ghost" size="sm" disabled={disabled} onClick={() => onChange(picked.replaces)} className={muted}>
                Remove
              </Button>
            </div>
          </>
        ) : given ? (
          <>
            <Tile image={image}>
              <Icon name="link" className={cn("text-muted-foreground", image ? "size-5" : "size-4")} />
            </Tile>
            <div className="min-w-0 flex-1 basis-48">
              {/* Plain text until the record is saved, as a chosen file's name is. */}
              <div className="flex min-w-0 text-sm text-foreground" title={given.link}>
                <LinkSpans text={typedLinkText(given.link)} />
              </div>
              <div className="text-xs text-muted-foreground">Link to another site. Saved as typed, nothing is downloaded.</div>
            </div>
            <div className={actions}>
              <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={startPasting}>
                Change link
              </Button>
              <Button type="button" variant="ghost" size="sm" disabled={disabled} onClick={() => onChange(given.replaces)} className={muted}>
                Remove
              </Button>
            </div>
          </>
        ) : removed ? (
          <>
            <HeldTile value={removed} image={image} />
            <div className="min-w-0 flex-1 basis-48">
              <div className="truncate text-sm text-muted-foreground line-through">{heldName(removed)}</div>
              <div className="text-xs text-muted-foreground">Removed when you save.</div>
            </div>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={disabled}
              onClick={() => {
                onChange(removed);
                // Back to what it was: Remove where there is one (a required field has none), else Replace.
                focusButton("Remove", "Replace");
              }}
            >
              Undo
            </Button>
          </>
        ) : held && isFileLink(held) ? (
          <>
            <HeldTile value={held} image={image} />
            <div className="min-w-0 flex-1 basis-48">
              <div className="flex min-w-0 items-center gap-1.5">
                <a href={held.url} target="_blank" rel="noopener noreferrer" title={held.url} className="flex min-w-0 text-sm font-medium text-foreground underline-offset-4 hover:underline">
                  <LinkSpans text={linkText(held)} />
                </a>
                <Icon name="external-link" className="size-3 shrink-0 text-muted-foreground" />
              </div>
              <div className="text-xs text-muted-foreground">Link to another site</div>
            </div>
            <div className={actions}>
              {replace}
              {removeHeld(held)}
            </div>
          </>
        ) : held && isInvalidFile(held) ? (
          <>
            <HeldTile value={held} image={image} />
            <div className="min-w-0 flex-1 basis-48">
              {/* Shown as it is stored, in muted text: never an anchor and never a picture, whatever it looks like. */}
              <div className="flex min-w-0 text-sm text-muted-foreground" title={held.value}>
                <LinkSpans text={held.value} />
              </div>
              <div className="text-xs text-muted-foreground">Not a valid file or link.</div>
            </div>
            <div className={actions}>
              {replace}
              {removeHeld(held)}
            </div>
          </>
        ) : held ? (
          <>
            <HeldTile value={held} image={image} />
            <div className="min-w-0 flex-1 basis-48">
              <a href={held.url} target="_blank" rel="noreferrer" className="block truncate text-sm font-medium text-foreground underline-offset-4 hover:underline">
                {held.filename}
              </a>
              <div className="text-xs text-muted-foreground">{storedFacts(held)}</div>
            </div>
            <div className={actions}>
              {replace}
              {removeHeld(held)}
            </div>
          </>
        ) : (
          <>
            <Tile image={image}>
              <Icon name="upload" className={cn("text-muted-foreground", image ? "size-5" : "size-4")} />
            </Tile>
            <div className="min-w-0 flex-1 basis-48">
              <div className="text-sm text-foreground">No file</div>
              <div className="text-xs text-muted-foreground">{emptyHint(field)}</div>
            </div>
            <div className={actions}>
              <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={open}>
                Choose file
              </Button>
              {takesLink && (
                <Button type="button" variant="ghost" size="sm" disabled={disabled} onClick={startPasting} className={muted}>
                  Paste link
                </Button>
              )}
            </div>
          </>
        )}
      </div>
      {problem !== null && (
        <p id={problemId} role="alert" className="flex items-center gap-1.5 text-xs text-foreground">
          <Icon name="circle-alert" className="size-3.5 shrink-0 text-destructive" />
          {problem}
        </p>
      )}
    </div>
  );
}
