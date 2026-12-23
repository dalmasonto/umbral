import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import {
  THEME_CHOICES,
  applyAppearance,
  readStoredTheme,
  resolveAppearance,
  storeTheme,
  type Appearance,
  type ThemeChoice,
} from "@/lib/theme";

const DARK_QUERY = "(prefers-color-scheme: dark)";

interface ThemeContextValue {
  /** What the user picked: light, dark, or system. */
  theme: ThemeChoice;
  /** What is applied right now (system resolved). */
  appearance: Appearance;
  choices: typeof THEME_CHOICES;
  setTheme: (choice: ThemeChoice) => void;
}

const ThemeContext = createContext<ThemeContextValue | null>(null);

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setThemeState] = useState<ThemeChoice>(() => readStoredTheme(window.localStorage) ?? "system");
  const [prefersDark, setPrefersDark] = useState(() => window.matchMedia(DARK_QUERY).matches);

  // `system` follows the operating system while the app is open.
  useEffect(() => {
    const query = window.matchMedia(DARK_QUERY);
    const onChange = (event: MediaQueryListEvent) => setPrefersDark(event.matches);
    query.addEventListener("change", onChange);
    return () => query.removeEventListener("change", onChange);
  }, []);

  const appearance = resolveAppearance(theme, prefersDark);
  useEffect(() => {
    applyAppearance(document.documentElement, appearance);
  }, [appearance]);

  const setTheme = useCallback((choice: ThemeChoice) => {
    storeTheme(window.localStorage, choice);
    setThemeState(choice);
  }, []);

  const value = useMemo<ThemeContextValue>(
    () => ({ theme, appearance, choices: THEME_CHOICES, setTheme }),
    [theme, appearance, setTheme],
  );
  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeContextValue {
  const value = useContext(ThemeContext);
  if (!value) throw new Error("useTheme must be used inside <ThemeProvider>");
  return value;
}
