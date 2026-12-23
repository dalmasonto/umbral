import { useEffect, useState } from "react";

/**
 * Counts down from `seconds` to 0, one tick per second, restarting whenever `trigger` changes (a new
 * rate-limit response). `undefined` or 0 means nothing to wait for. Used for the login throttle's
 * `Retry-After`.
 */
export function useCountdown(seconds: number | undefined, trigger: unknown): number {
  const [left, setLeft] = useState(0);
  useEffect(() => {
    if (!seconds) {
      setLeft(0);
      return;
    }
    setLeft(seconds);
    const id = window.setInterval(() => {
      setLeft((current) => {
        if (current <= 1) {
          window.clearInterval(id);
          return 0;
        }
        return current - 1;
      });
    }, 1000);
    return () => window.clearInterval(id);
  }, [seconds, trigger]);
  return left;
}
