import { useEffect, useState } from "react";
import { cssToHex } from "@/lib/color";
import type { ChartTheme } from "@/features/widgets/chart-options";

const read = (name: string) => cssToHex(getComputedStyle(document.documentElement).getPropertyValue(name));

/** The charts' colours, from the design tokens as the page has them right now. */
export function readChartTheme(): ChartTheme {
  const root = document.documentElement;
  return {
    series: [1, 2, 3, 4, 5].map((n) => read(`--chart-${n}`)),
    ink: read("--muted-foreground"),
    grid: read("--border"),
    surface: read("--card"),
    foreground: read("--foreground"),
    dark: root.classList.contains("dark"),
    fontFamily: getComputedStyle(root).getPropertyValue("--font-sans").trim() || "Inter, sans-serif",
  };
}

/**
 * The chart theme, re-read when the page switches theme. It watches the <html> element itself rather than the
 * theme provider's state, because the attribute is written in an effect that runs after this component's own:
 * reading on the state change would read the old theme's colours.
 */
export function useChartTheme(): ChartTheme {
  const [theme, setTheme] = useState(readChartTheme);
  useEffect(() => {
    const observer = new MutationObserver(() => setTheme(readChartTheme()));
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["class", "data-theme"] });
    return () => observer.disconnect();
  }, []);
  return theme;
}
