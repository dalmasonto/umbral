import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import {
  THEMES,
  appearanceOf,
  applyTheme,
  readStoredTheme,
  storeTheme,
  systemTheme,
  type Appearance,
  type ThemeName,
} from "@/lib/theme";

interface ThemeContextValue {
  theme: ThemeName;
  appearance: Appearance;
  themes: typeof THEMES;
  setTheme: (name: ThemeName) => void;
}

const ThemeContext = createContext<ThemeContextValue | null>(null);

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setThemeState] = useState<ThemeName>(
    () => readStoredTheme(window.localStorage) ?? systemTheme(window.matchMedia("(prefers-color-scheme: dark)").matches),
  );

  useEffect(() => {
    applyTheme(document.documentElement, theme);
  }, [theme]);

  const setTheme = useCallback((name: ThemeName) => {
    storeTheme(window.localStorage, name);
    setThemeState(name);
  }, []);

  const value = useMemo<ThemeContextValue>(
    () => ({ theme, appearance: appearanceOf(theme), themes: THEMES, setTheme }),
    [theme, setTheme],
  );
  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeContextValue {
  const value = useContext(ThemeContext);
  if (!value) throw new Error("useTheme must be used inside <ThemeProvider>");
  return value;
}
