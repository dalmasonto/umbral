import type { FileInvalid, FileLink } from "@/lib/api-types";

/** A link a file or image column holds, as the server describes it (`kind: "link"`). Never a file: it has no key, size or thumbnail. */
export const isFileLink = (value: unknown): value is FileLink =>
  typeof value === "object" && value !== null && (value as FileLink).kind === "link" && typeof (value as FileLink).url === "string" && typeof (value as FileLink).host === "string";

/** A value a file or image column holds that is neither a file nor a link (`kind: "invalid"`): text, and only text. */
export const isInvalidFile = (value: unknown): value is FileInvalid =>
  typeof value === "object" && value !== null && (value as FileInvalid).kind === "invalid" && typeof (value as FileInvalid).value === "string";
