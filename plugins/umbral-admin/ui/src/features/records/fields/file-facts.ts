import { formatBytes } from "@/lib/format";
import type { FileDescriptor, FileLink, SchemaField } from "@/lib/api-types";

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

/**
 * The line under an empty file field, from the field's own settings: "PDF or PNG, up to 10 MB. Drop one here, choose it, or paste a link."
 * (the last clause only on a field that takes a link). The types and the limit apply to an upload, not to a link, which is never fetched.
 */
export function emptyHint(field: Pick<SchemaField, "accept" | "max_size"> & { takes_link?: boolean }): string {
  const types = acceptedWords(field.accept);
  const limit = field.max_size ? `up to ${formatBytes(field.max_size)}` : "";
  const sentence = [types, limit].filter(Boolean).join(", ");
  const text = sentence === "" ? "" : `${sentence.charAt(0).toUpperCase()}${sentence.slice(1)}.`;
  return [text, field.takes_link ? "Drop one here, choose it, or paste a link." : "Drop one here or choose it."].filter(Boolean).join(" ");
}

/** The longest link a column keeps, in bytes (the server's `MAX_LINK_LEN`). */
const MAX_LINK_BYTES = 2048;

/**
 * Why a link cannot be kept, in the server's own sentences, or null. The same rules in the same order as `FileField::link_problem`, applied to the
 * raw text because the raw text is what is stored: https only (the scheme, `http:`, `javascript:` and a bare `example.com` all get "must start with
 * https://"), a host, no user name or password, no spaces, control characters or backslashes. It checks the SHAPE only: the admin never sees what a
 * link points to, so it cannot say that anything is there, and an upload's type and size limits do not apply to a link. The server checks again
 * on save and its sentence wins.
 */
export function linkProblem(link: string): string | null {
  if (new TextEncoder().encode(link).length > MAX_LINK_BYTES) return "The link must be at most 2048 characters long.";
  if (/[\p{Cc}\p{White_Space}]/u.test(link)) return "The link must not contain spaces or control characters.";
  if (link.includes("\\")) return "The link must not contain a backslash.";
  if (link.slice(0, 8).toLowerCase() !== "https://") return "The link must start with https://";
  const rest = link.slice(8);
  if (rest === "" || /^[/?#:@]/.test(rest)) return "This is not a link.";
  let parsed: URL;
  try {
    parsed = new URL(link);
  } catch {
    return "This is not a link.";
  }
  if (parsed.username !== "" || parsed.password !== "") return "The link must not contain a user name or password.";
  if (parsed.hostname === "") return "This is not a link.";
  return null;
}

/**
 * A saved link as its row's first line reads: the site from `host` (the server sends it lower-cased and in its ASCII form, so a look-alike domain
 * shows as what it is), then the rest of the address from `url`, without a lone trailing slash. "youtube.com/watch?v=3fClubTour0".
 */
export function linkText(link: Pick<FileLink, "url" | "host">): string {
  try {
    const parsed = new URL(link.url);
    const rest = `${parsed.pathname}${parsed.search}${parsed.hash}`;
    return `${link.host}${rest === "/" ? "" : rest}`;
  } catch {
    return link.host;
  }
}

/** A link that was typed and not saved yet, as its row's first line reads: the address without its `https://`. */
export const typedLinkText = (link: string): string => link.replace(/^https:\/\//i, "");

/**
 * A link's text in two parts for a row that is too narrow: the start shrinks with an ellipsis and the last 20 characters never do, because a link
 * cut at the end loses its file name or its video id, the part that tells two links to one site apart.
 */
export function middleCut(text: string, keep = 20): [head: string, tail: string] {
  return text.length <= keep ? [text, ""] : [text.slice(0, text.length - keep), text.slice(text.length - keep)];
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
