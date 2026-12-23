/**
 * The production policy (`default-src 'self'`, no `'unsafe-inline'`) blocks every inline <style>, and a blocked style is a reported
 * violation. Three libraries append one on their own unless told not to; these pin that each is held back, so a dependency bump or a
 * new chart cannot quietly bring the violations back. The whole app is also measured in a real browser under the policy:
 * `npm run check:csp` (scripts/csp-check.mjs).
 */
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { toast } from "sonner";
import { describe, expect, it } from "vitest";
import { sonnerWithoutInlineStyle } from "../../vite.config";
import { json, renderApp, signedInServer, superuserBootstrap } from "@/__tests__/harness";
import { cartesian, donut, heatmap, radial, sparkline, type ChartTheme } from "@/features/widgets/chart-options";

const theme: ChartTheme = { series: ["#0000f1", "#f1a000", "#00f1a0", "#f1f100", "#f100f1"], ink: "#666666", grid: "#dddddd", surface: "#ffffff", foreground: "#111111", dark: false, fontFamily: "Inter" };

const styleElements = () => document.querySelectorAll("style").length;

describe("ApexCharts", () => {
  it("is told not to append inline styles, whatever the chart: its stylesheet ships with the app", () => {
    const x = [{ name: "a", points: [{ x: "Mon", y: 1 }] }];
    const configs = [
      cartesian("line", { kind: "line", x_type: "category", series: x }, theme),
      cartesian("bar", { kind: "bar", x_type: "category", series: x }, theme),
      donut({ kind: "donut", slices: [{ label: "a", value: 1 }] }, theme),
      radial({ kind: "radial", tracks: [{ label: "a", value: 1 }] }, theme),
      heatmap({ kind: "heatmap", rows: [{ name: "Mon", cells: [{ x: "0", y: 1 }] }] }, theme),
      sparkline([1, 2, 3], theme),
    ];
    for (const config of configs) expect(config.options.chart?.injectStyleSheet, `${config.type} chart`).toBe(false);
  });
});

describe("Sonner", () => {
  // vitest runs from the project root, where node_modules is.
  const SONNER = resolve(process.cwd(), "node_modules/sonner/dist/index.mjs");
  const transform = (code: string, id: string) => {
    const plugin = sonnerWithoutInlineStyle() as unknown as { transform: (code: string, id: string) => { code: string } | null };
    return plugin.transform(code, id);
  };

  it("loses the call that appends its whole stylesheet as an inline <style> when it is imported (the CSS is imported as a file)", () => {
    const real = readFileSync(SONNER, "utf8");
    expect(real, "this Sonner no longer inserts its CSS the way the transform expects: look at how it does now").toMatch(/^__insertCSS\(/m);
    const result = transform(real, SONNER);
    expect(result).not.toBeNull();
    expect(result!.code).not.toMatch(/^__insertCSS\(/m);
    // Everything else is untouched, including the function the call used (it is simply no longer called).
    expect(result!.code).toContain("function __insertCSS(code)");
    expect(result!.code.length).toBeLessThan(real.length);
  });

  it("fails the build when the call is not there to remove, instead of shipping a module nobody checked", () => {
    expect(() => transform("export const Toaster = () => null;", SONNER)).toThrow(/sonner no longer calls __insertCSS/);
  });

  it("leaves every other module alone", () => {
    expect(transform('__insertCSS("a{}");', "/app/node_modules/other/index.mjs")).toBeNull();
    expect(transform('__insertCSS("a{}");', "/app/src/main.tsx")).toBeNull();
  });

  it("imports without appending a <style>, and a toast does not either", async () => {
    // Absolute, not before-and-after: the call this guards runs when Sonner is imported, before any test starts.
    renderApp({ api: signedInServer() });
    await screen.findByRole("heading", { name: "Dashboard" });
    act(() => void toast("Saved"));
    await screen.findByText("Saved");
    expect(styleElements()).toBe(0);
  });
});

describe("dialogs, sheets and menus", () => {
  it("open without the scroll lock appending an inline <style> (the shell never scrolls the document, so it has nothing to hide)", async () => {
    renderApp({ api: signedInServer({ "GET /staff/api/bootstrap": () => json(200, superuserBootstrap()) }), entries: ["/staff/app/"] });
    await screen.findByRole("heading", { name: "Dashboard" });
    expect(styleElements()).toBe(0);

    // The search dialog and the account menu are both Radix, which asks react-remove-scroll for its lock.
    await userEvent.keyboard("{Control>}k{/Control}");
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
    expect(styleElements()).toBe(0);
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

    await userEvent.click(screen.getByRole("button", { name: /^Account menu/ }));
    expect(await screen.findByRole("menu")).toBeInTheDocument();
    expect(styleElements()).toBe(0);
  });

  it("still stop the page behind an open dialog from scrolling: what went is the inline <style>, not the lock (that is JavaScript)", async () => {
    renderApp({ api: signedInServer() });
    await screen.findByRole("heading", { name: "Dashboard" });
    const wheel = (target: Element) => {
      const event = new WheelEvent("wheel", { deltaY: 120, bubbles: true, cancelable: true });
      target.dispatchEvent(event);
      return event.defaultPrevented;
    };
    const behind = screen.getByRole("heading", { name: "Dashboard" });
    expect(wheel(behind), "nothing is open: the page scrolls as it always does").toBe(false);

    await userEvent.keyboard("{Control>}k{/Control}");
    await screen.findByRole("dialog");
    // react-remove-scroll cancels wheel and touch scrolling outside the open dialog with its own listeners, no stylesheet involved.
    await waitFor(() => expect(wheel(behind)).toBe(true));

    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(wheel(behind)).toBe(false);
  });
});
