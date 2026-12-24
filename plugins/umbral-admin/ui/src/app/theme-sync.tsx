import { useEffect } from "react";
import { useBootstrapData } from "@/app/session";
import { useTheme } from "@/lib/theme-provider";

/**
 * The theme is the person's, so the account holds it (`prefs.theme`) and every device follows it. `localStorage` keeps a copy so the page can be
 * painted in the right theme before the account's answer arrives (`public/theme-init.js`); once signed in, the account's value is what shows,
 * whenever it differs from what is showing: a change made on another device, or a save that failed and was put back. Signed out (the login
 * screen) there is no account, and the browser's copy is all there is.
 */
export function ThemeSync() {
  const { prefs } = useBootstrapData();
  const { setTheme } = useTheme();
  useEffect(() => {
    setTheme(prefs.theme);
  }, [prefs.theme, setTheme]);
  return null;
}
