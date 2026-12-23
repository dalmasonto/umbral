import { useState, type ReactNode } from "react";

/**
 * A stored picture, or `fallback` once the browser has reported that it cannot be loaded: blocked by the page's policy, missing from
 * storage, or timed out. The picture stays until then, so the fallback never shows while the picture is still on its way. A new `src`
 * (the file was replaced) is tried again, not judged by the old one's failure.
 */
export function StoredPicture({ src, alt, className, fallback }: { src: string; alt: string; className?: string; fallback: ReactNode }) {
  const [failed, setFailed] = useState<string | null>(null);
  if (failed === src) return <>{fallback}</>;
  return <img src={src} alt={alt} className={className} onError={() => setFailed(src)} />;
}
