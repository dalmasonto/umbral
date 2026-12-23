/** Hand a file the server sent to the browser's download, under the name the server gave it. */
export function saveBlob(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.rel = "noopener";
  document.body.append(link);
  link.click();
  link.remove();
  // After the click has been handled; revoking sooner can cancel the download.
  window.setTimeout(() => URL.revokeObjectURL(url), 0);
}
