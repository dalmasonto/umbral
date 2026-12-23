import { render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Icon, resetIconWarnings, toPascalName } from "../icon";
import { CURATED_ICONS } from "@/lib/icons-curated";
import { lookupIcon } from "@/lib/icons-all";

let warn: ReturnType<typeof vi.spyOn>;
beforeEach(() => {
  resetIconWarnings();
  warn = vi.spyOn(console, "warn").mockImplementation(() => {});
});
afterEach(() => warn.mockRestore());

describe("toPascalName", () => {
  it("converts the server's kebab-case and normalises sloppy input", () => {
    expect(toPascalName("file-text")).toBe("FileText");
    expect(toPascalName("table-2")).toBe("Table2");
    expect(toPascalName("grid-3x3")).toBe("Grid3x3");
    expect(toPascalName("  File_Text ")).toBe("FileText");
  });

  it("rejects what cannot be a Lucide name", () => {
    expect(toPascalName("")).toBeNull();
    expect(toPascalName("file text!")).toBeNull();
    expect(toPascalName("../x")).toBeNull();
    expect(toPascalName("-x")).toBeNull();
  });
});

describe("Icon", () => {
  it("renders a curated icon on the first render, with no lazy load", () => {
    const { container } = render(<Icon name="file-text" />);
    expect(container.querySelector("svg")).toBeInTheDocument();
    expect(warn).not.toHaveBeenCalled();
  });

  it("resolves legacy alias names from the curated set too", () => {
    const { container } = render(<Icon name="alert-circle" />);
    expect(container.querySelector("svg")).toBeInTheDocument();
  });

  it("loads any other valid Lucide name from the lazy library", async () => {
    const { container } = render(<Icon name="anchor" />);
    // While the library loads, an empty sized <svg> reserves the box; it is not the icon.
    expect(container.querySelector("svg")).toBeInTheDocument();
    expect(container.querySelector("svg.lucide-anchor")).not.toBeInTheDocument();
    await waitFor(() => expect(container.querySelector("svg.lucide-anchor")).toBeInTheDocument());
    expect(warn).not.toHaveBeenCalled();
  });

  it("shows the fallback and reports an unknown name once", async () => {
    const { container, rerender } = render(<Icon name="definitely-not-an-icon" />);
    await waitFor(() => expect(container.querySelector("svg")).toBeInTheDocument());
    rerender(<Icon name="definitely-not-an-icon" className="size-4" />);
    expect(warn).toHaveBeenCalledTimes(1);
    expect(String(warn.mock.calls[0]![0])).toContain("definitely-not-an-icon");
  });

  it("shows the fallback, and reports, for a name that cannot be an icon", () => {
    const { container } = render(<Icon name="not an icon!" />);
    expect(container.querySelector("svg")).toBeInTheDocument();
    expect(warn).toHaveBeenCalledTimes(1);
  });

  it("shows the fallback quietly when the model declared no icon", () => {
    const { container } = render(<Icon name={null} fallback="table-2" />);
    expect(container.querySelector("svg")).toBeInTheDocument();
    expect(warn).not.toHaveBeenCalled();
  });
});

describe("the curated set", () => {
  it("is the real Lucide components: every entry matches the library's own export (no typos, aliases intact)", () => {
    // Collect every mismatch so one run shows them all, not just the first.
    const mismatched = Object.entries(CURATED_ICONS)
      .filter(([key, component]) => lookupIcon(key) !== component)
      .map(([key]) => key);
    expect(mismatched).toEqual([]);
  });

  it("holds the fallback and the theme icons", () => {
    for (const key of ["CircleHelp", "Sun", "Moon", "Monitor"]) expect(CURATED_ICONS[key]).toBeDefined();
  });
});
