import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { describe, expect, it } from "vitest";
import type { ListColumn } from "@/lib/api-types";
import { Cell, type CellProps } from "../cells";

const NOW = new Date("2026-12-23T12:00:00Z");
const format = { locale: "en-US", timeZone: "UTC", now: NOW };

const col = (kind: ListColumn["kind"], type = "text"): CellProps["column"] => ({ kind, type });

function cell(props: Partial<CellProps> & Pick<CellProps, "value" | "column">) {
  return render(
    <MemoryRouter basename="/staff/app" initialEntries={["/staff/app/"]}>
      <Cell format={format} {...props} />
    </MemoryRouter>,
  );
}

describe("null is not the same as empty", () => {
  it("null shows a dash that says there is no value", () => {
    cell({ value: null, column: col("text") });
    expect(screen.getByLabelText("No value")).toHaveTextContent("—");
  });

  it("an empty string says it is empty, an empty list says None", () => {
    cell({ value: "", column: col("text") });
    expect(screen.getByText("empty")).toBeInTheDocument();
    cell({ value: [], column: col("multiselect") });
    expect(screen.getByText("None")).toBeInTheDocument();
  });
});

describe("numbers", () => {
  it("are grouped, with tabular figures so columns line up", () => {
    cell({ value: 6706, column: col("number", "integer") });
    expect(screen.getByText("6,706")).toHaveClass("tabular-nums");
  });

  it("keep a decimal string's digits exactly", () => {
    cell({ value: "12345.50", column: col("number", "decimal") });
    expect(screen.getByText("12,345.50")).toBeInTheDocument();
  });
});

describe("booleans", () => {
  it("are icons with an accessible name, and false is not confused with null", () => {
    const { unmount } = cell({ value: true, column: col("bool") });
    // The check is ink, not the success green: only a yes draws the eye and it does not depend on a theme's green.
    expect(screen.getByRole("img", { name: "Yes" })).toHaveClass("text-foreground");
    expect(screen.getByRole("img", { name: "Yes" })).not.toHaveClass("text-success");
    unmount();
    const second = cell({ value: false, column: col("bool") });
    // False is a muted dash, not a cross: a column of booleans is a column of checks with gaps.
    expect(screen.getByRole("img", { name: "No" })).toHaveClass("text-muted-foreground");
    expect(screen.getByRole("img", { name: "No" }).getAttribute("class")).toContain("lucide-minus");
    second.unmount();
    cell({ value: null, column: col("bool") });
    expect(screen.getByLabelText("No value")).toBeInTheDocument();
  });

  it("use the model's declared badge when it has one", () => {
    cell({ value: true, column: col("bool"), badges: { true: { label: "Subscribed", tone: "success" } } });
    expect(screen.getByText("Subscribed")).toHaveClass("text-success");
  });
});

describe("dates", () => {
  it("show a localized absolute date, with the relative time and the raw value on hover", () => {
    cell({ value: "2026-12-23T09:00:00Z", column: col("datetime-local", "datetime") });
    const time = screen.getByText("Dec 23, 2026, 9:00 AM");
    expect(time.tagName).toBe("TIME");
    expect(time).toHaveAttribute("datetime", "2026-12-23T09:00:00.000Z");
    expect(time).toHaveAttribute("title", "3 hours ago · 2026-12-23T09:00:00Z");
  });

  it("show a date as that day, with no time", () => {
    cell({ value: "2026-12-01", column: col("date", "date") });
    expect(screen.getByText("Dec 1, 2026")).toBeInTheDocument();
  });

  it("show a value that is not a date as it is, instead of 'Invalid Date'", () => {
    cell({ value: "sometime", column: col("date", "date") });
    expect(screen.getByText("sometime")).toBeInTheDocument();
  });
});

describe("choices", () => {
  const field = { choices: [{ value: "active", label: "Active" }, { value: "overdue", label: "Overdue" }] };

  it("show the choice's label, coloured by the declared tone and icon", () => {
    cell({ value: "overdue", column: col("select"), field, badges: { overdue: { tone: "warning", icon: "triangle-alert" } } });
    const badge = screen.getByText("Overdue");
    expect(badge).toHaveClass("text-warning");
    expect(badge.querySelector("svg")).toBeInTheDocument();
  });

  it("draw neutral when nothing is declared, and show the raw value for one that is not a choice", () => {
    cell({ value: "active", column: col("select"), field });
    expect(screen.getByText("Active")).toHaveClass("text-muted-foreground");
    cell({ value: "legacy", column: col("select"), field });
    expect(screen.getByText("legacy")).toBeInTheDocument();
  });
});

describe("relations", () => {
  it("a foreign key is a link to the related record, under the admin base", () => {
    cell({ value: { id: 7, table: "accounts", label: "Ada" }, column: col("fk", "fk") });
    expect(screen.getByRole("link", { name: "Ada" })).toHaveAttribute("href", "/staff/app/models/accounts?record=7");
  });

  it("is 'Restricted', never a bare id, when the viewer may not see that model", () => {
    cell({ value: { id: 7, table: "accounts", label: null }, column: col("fk", "fk") });
    expect(screen.getByText("Restricted")).toBeInTheDocument();
    expect(screen.queryByRole("link")).not.toBeInTheDocument();
    expect(screen.queryByText("7")).not.toBeInTheDocument();
  });

  it("a many-to-many shows the first two as links and counts the rest", () => {
    const records = ["Founding", "SLA", "Beta"].map((label, id) => ({ id, table: "tags", label }));
    cell({ value: records, column: col("m2m", "m2m") });
    expect(screen.getByRole("link", { name: "Founding" })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "SLA" })).toBeInTheDocument();
    expect(screen.queryByText("Beta")).not.toBeInTheDocument();
    expect(screen.getByText("+1")).toBeInTheDocument();
  });
});

describe("long and structured values", () => {
  it("truncate long text and keep the whole of it on hover", () => {
    const long = "x".repeat(300);
    cell({ value: long, column: col("text") });
    const el = screen.getByText(long);
    expect(el).toHaveClass("truncate");
    expect(el).toHaveAttribute("title", long);
  });

  it("show JSON as a compact monospace preview, the pretty form on hover", () => {
    cell({ value: { plan: "PRM-A", seats: 14 }, column: col("json", "json") });
    const el = screen.getByText('{"plan":"PRM-A","seats":14}');
    expect(el).toHaveClass("font-mono", "truncate");
    expect(el.getAttribute("title")).toContain('"plan": "PRM-A"');
  });

  it("show markdown as one collapsed line", () => {
    cell({ value: "# Title\n\nSome **bold**\ntext", column: col("markdown") });
    expect(screen.getByText("# Title Some **bold** text")).toBeInTheDocument();
  });
});

describe("files", () => {
  const descriptor = {
    key: "uploads/invoice.pdf",
    filename: "invoice.pdf",
    size: 2048,
    mime: "application/pdf",
    preview_kind: "pdf" as const,
    url: "/media/invoice.pdf",
    thumbnail_url: null,
    language: null,
    width: null,
    height: null,
  };

  it("a file is its name as a link that opens it in a new tab, with its size on hover and not in the cell", () => {
    cell({ value: descriptor, column: col("file") });
    const link = screen.getByRole("link", { name: "invoice.pdf" });
    expect(link).toHaveAttribute("href", "/media/invoice.pdf");
    expect(link).toHaveAttribute("target", "_blank");
    expect(link).toHaveAttribute("title", "invoice.pdf (2 KB)");
    expect(link).not.toHaveTextContent("KB");
  });

  it("a file stored with no recorded size says only its name, never '0 KB'", () => {
    // A file stored before the storage plugin was installed has no `media_file` row, so the server sends `size: null`.
    cell({ value: { ...descriptor, size: null }, column: col("file") });
    const link = screen.getByRole("link", { name: "invoice.pdf" });
    expect(link).toHaveTextContent(/^invoice\.pdf$/);
    expect(link).toHaveAttribute("title", "invoice.pdf");
  });

  it("a thumbnail that cannot be loaded is the image mark in the same 24px tile, and the link keeps its name and address", () => {
    cell({
      value: { ...descriptor, filename: "logo.png", mime: "image/png", preview_kind: "image", thumbnail_url: "/media/logo.thumb.png" },
      column: col("image"),
    });
    // Still on its way: the picture is there, the mark is not.
    const picture = screen.getByRole("img", { name: "logo.png" });
    expect(picture.closest("a")!.querySelector("svg")).toBeNull();

    fireEvent.error(picture);
    const link = screen.getByRole("link", { name: "logo.png" });
    expect(link).toHaveAttribute("href", "/media/invoice.pdf");
    expect(link).toHaveClass("size-6");
    expect(link.querySelector("svg.lucide-image")).not.toBeNull();
    expect(screen.queryByRole("img", { name: "logo.png" })).not.toBeInTheDocument();
  });

  it("an image is its 24px thumbnail, and it links to the full picture", () => {
    cell({
      value: { ...descriptor, filename: "logo.png", mime: "image/png", preview_kind: "image", thumbnail_url: "/media/logo.thumb.png" },
      column: col("image"),
    });
    const picture = screen.getByRole("img", { name: "logo.png" });
    expect(picture).toHaveAttribute("src", "/media/logo.thumb.png");
    expect(picture.closest("a")).toHaveAttribute("href", "/media/invoice.pdf");
    expect(picture.closest("a")).toHaveClass("size-6");
  });
});
