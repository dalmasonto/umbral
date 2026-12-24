/**
 * Where the record surface can send you. The Sheet and the full-page route share one surface and differ only in
 * these, so every button on it works the same in both (and, being URLs, in a shared link).
 */
export interface RecordNav {
  toPreview: (id: string) => void;
  toEdit: (id: string) => void;
  toHistory: (id: string) => void;
  toCreate: () => void;
  /** Leave the record: close the Sheet, or go back to the model's list from the full page. */
  close: () => void;
  /** Leave the record because it no longer exists (it was deleted): the same as `close`, and the list behind the Sheet is told which record went. */
  deleted: (id: string) => void;
}
