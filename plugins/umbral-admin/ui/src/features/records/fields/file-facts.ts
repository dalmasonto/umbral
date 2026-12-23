import { formatBytes } from "@/lib/format";
import type { FileDescriptor, SchemaField } from "@/lib/api-types";

/** A file's short type for a facts line: "PDF", "PNG". The extension says it best ("DOCX"), the MIME subtype is the fallback. */
export function typeLabel(mime: string, filename: string): string {
  const extension = /\.([A-Za-z0-9]{1,5})$/.exec(filename)?.[1];
  if (extension) return extension.toUpperCase();
  const subtype = mime.split("/")[1]?.split("+")[0]?.split(";")[0];
  return subtype ? subtype.toUpperCase() : "File";
}

/** How an `accept` entry reads: "application/pdf" is "PDF", "image/svg+xml" is "SVG", "image/*" is "images". */
function acceptLabel(entry: string): string {
  if (entry === "*/*") return "any file";
  const [type, subtype] = entry.split("/");
  if (subtype === "*") return type === "image" ? "images" : type === "video" ? "videos" : type === "audio" ? "audio files" : `${type} files`;
  return (subtype ?? entry).split("+")[0]!.toUpperCase();
}

/** "PDF or PNG", "PNG, JPEG or GIF", or "" when any type is accepted (an empty or missing list). */
export function acceptedWords(accept: string[] | null | undefined): string {
  const labels = [...new Set((accept ?? []).map(acceptLabel))];
  if (labels.length === 0 || labels.includes("any file")) return "";
  if (labels.length === 1) return labels[0]!;
  return `${labels.slice(0, -1).join(", ")} or ${labels.at(-1)}`;
}

/** The line under an empty file field, from the field's own settings: "PDF or PNG, up to 10 MB." or "Up to 10 MB." */
export function emptyHint(field: Pick<SchemaField, "accept" | "max_size">): string {
  const types = acceptedWords(field.accept);
  const limit = field.max_size ? `up to ${formatBytes(field.max_size)}` : "";
  const sentence = [types, limit].filter(Boolean).join(", ");
  const text = sentence === "" ? "" : `${sentence.charAt(0).toUpperCase()}${sentence.slice(1)}.`;
  return [text, "Drop one here or choose it."].filter(Boolean).join(" ");
}

/** Whether a MIME type is one the field accepts (`image/*` covers every image type). A file whose type the browser could not tell is let through: the server reads its bytes. */
function accepted(mime: string, accept: string[]): boolean {
  if (accept.length === 0 || mime === "") return true;
  return accept.some((entry) => (entry.endsWith("/*") ? mime.startsWith(entry.slice(0, -1)) : entry === "*/*" || entry.toLowerCase() === mime.toLowerCase()));
}

/**
 * Why a chosen file cannot be saved, in the wording of the server's own sentences, or null. Checked the moment it is chosen
 * (the server checks again, and also reads the first bytes), so a person never waits for a save to learn it is too big.
 */
export function fileProblem(field: Pick<SchemaField, "accept" | "max_size">, file: Pick<File, "name" | "size" | "type">): string | null {
  if (field.max_size && file.size > field.max_size) return `This file is ${formatBytes(file.size)}. The limit is ${formatBytes(field.max_size)}.`;
  const accept = field.accept ?? [];
  if (!accepted(file.type, accept)) return `This is a ${typeLabel(file.type, file.name)} file. Accepted: ${acceptedWords(accept).replace(" or ", ", ")}.`;
  return null;
}

/** "PNG, 212 KB" for a stored file; the type alone when no size was recorded (never "0 KB"). */
export function storedFacts(file: Pick<FileDescriptor, "mime" | "filename" | "size">): string {
  const type = typeLabel(file.mime, file.filename);
  return file.size === null ? type : `${type}, ${formatBytes(file.size)}`;
}

/** "PNG, 640 by 480, 212 KB" for a file just chosen: its width and height are known only once the browser has read it. */
export function chosenFacts(file: Pick<File, "name" | "size" | "type">, dimensions: { width: number; height: number } | null): string {
  const parts = [typeLabel(file.type, file.name), ...(dimensions ? [`${dimensions.width} by ${dimensions.height}`] : []), formatBytes(file.size)];
  return parts.join(", ");
}
