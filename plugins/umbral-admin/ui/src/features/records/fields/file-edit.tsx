import { useEffect, useRef, useState, type DragEvent } from "react";
import { Icon } from "@/components/icon";
import { Button } from "@/components/ui/button";
import { StoredPicture } from "@/components/stored-picture";
import { chosenFacts, emptyHint, fileProblem, storedFacts } from "@/features/records/fields/file-facts";
import type { EditProps } from "@/features/records/fields/types";
import { isPickedFile, isRemovedFile, isStoredFile } from "@/features/records/field-codecs";
import type { FileDescriptor } from "@/lib/api-types";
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

function StoredTile({ file, image }: { file: FileDescriptor; image: boolean }) {
  return (
    <Tile image={image}>
      {image && file.preview_kind === "image" ? (
        <StoredPicture src={file.thumbnail_url ?? file.url} alt="" className="size-full object-cover" fallback={<Icon name="image" className="size-5 text-muted-foreground" />} />
      ) : (
        <Icon name={image ? "image" : "file-text"} className={cn("text-muted-foreground", image ? "size-5" : "size-4")} />
      )}
    </Tile>
  );
}

/**
 * A file or image field: one bordered row (a tile, the name and what is known about the file, and what can be done to
 * it) that keeps its height in every state. A file is chosen here and sent with the record on Save, so Cancel leaves
 * the stored file as it was. A file that is too large or of a type the field does not accept is refused the moment it
 * is chosen, with the reason, and Save waits; the server checks again, and its sentence is shown word for word.
 */
export function FileEdit({ field, value, onChange, id, invalid, describedBy, disabled }: EditProps) {
  const input = useRef<HTMLInputElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [over, setOver] = useState(false);
  const image = field.kind === "image";
  const picked = isPickedFile(value) ? value : null;
  const removed = isRemovedFile(value) ? value.removed : null;
  const stored = isStoredFile(value) ? value : null;
  const dimensions = usePreview(picked?.picked ?? null, canvas);
  const problem = picked?.problem ?? null;
  const problemId = `${id}-problem`;

  // What the field held before anything was chosen, so that removing the chosen file puts it back.
  const before: FileDescriptor | null = picked ? picked.replaces : (stored ?? removed);
  const choose = (file: File) => onChange({ picked: file, replaces: before, problem: fileProblem(field, file) });
  const open = () => input.current?.click();
  const accept = field.accept && field.accept.length > 0 ? field.accept.join(",") : undefined;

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

  const empty = !picked && !stored && !removed;
  const frame = cn(
    "flex items-center gap-3 rounded-lg border bg-card p-3 transition-shadow",
    empty ? "border-dashed" : "border-solid",
    problem !== null || invalid ? "border-destructive" : "border-input",
    over && "ring-2 ring-ring",
  );
  const ids = [describedBy, problem !== null && problemId].filter(Boolean).join(" ") || undefined;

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
      <div role="group" aria-label={field.label} aria-describedby={ids} className={frame} onDragEnter={onDrag} onDragOver={onDrag} onDragLeave={(event) => !event.currentTarget.contains(event.relatedTarget as Node | null) && setOver(false)} onDrop={onDrop}>
        {picked ? (
          <>
            <Tile image={image}>
              <Icon name={image ? "image" : "file-text"} className={cn("text-muted-foreground", image ? "size-5" : "size-4")} />
              {image && <canvas ref={canvas} aria-hidden="true" className={cn("absolute inset-0 size-full", dimensions === null && "hidden")} />}
            </Tile>
            <div className="min-w-0 flex-1">
              <div className="truncate text-sm text-foreground">{picked.picked.name}</div>
              <div className="text-xs text-muted-foreground">{problem === null ? `${chosenFacts(picked.picked, dimensions)}. Sent when you save.` : chosenFacts(picked.picked, dimensions)}</div>
            </div>
            <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={open}>
              Choose another
            </Button>
            <Button type="button" variant="ghost" size="sm" disabled={disabled} onClick={() => onChange(picked.replaces)} className="text-muted-foreground">
              Remove
            </Button>
          </>
        ) : removed ? (
          <>
            <StoredTile file={removed} image={image} />
            <div className="min-w-0 flex-1">
              <div className="truncate text-sm text-muted-foreground line-through">{removed.filename}</div>
              <div className="text-xs text-muted-foreground">Removed when you save.</div>
            </div>
            <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={() => onChange(removed)}>
              Undo
            </Button>
          </>
        ) : stored ? (
          <>
            <StoredTile file={stored} image={image} />
            <div className="min-w-0 flex-1">
              <a href={stored.url} target="_blank" rel="noreferrer" className="block truncate text-sm font-medium text-foreground underline-offset-4 hover:underline">
                {stored.filename}
              </a>
              <div className="text-xs text-muted-foreground">{storedFacts(stored)}</div>
            </div>
            <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={open}>
              Replace
            </Button>
            {/* A required file cannot be cleared: the server would refuse it, so the way to do it is not offered. */}
            {!field.required && (
              <Button type="button" variant="ghost" size="sm" disabled={disabled} onClick={() => onChange({ removed: stored })} className="text-muted-foreground">
                Remove
              </Button>
            )}
          </>
        ) : (
          <>
            <Tile image={false}>
              <Icon name="upload" className="size-4 text-muted-foreground" />
            </Tile>
            <div className="min-w-0 flex-1">
              <div className="text-sm text-foreground">No file</div>
              <div className="text-xs text-muted-foreground">{emptyHint(field)}</div>
            </div>
            <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={open}>
              Choose file
            </Button>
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
