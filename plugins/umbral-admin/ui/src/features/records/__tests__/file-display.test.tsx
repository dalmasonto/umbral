import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { describe, expect, it } from "vitest";
import { schemaField } from "@/__tests__/harness";
import { FileDisplay } from "../fields/displays";

const descriptor = {
  filename: "invoice.pdf",
  size: 2048 as number | null,
  mime: "application/pdf",
  preview_kind: "pdf" as const,
  url: "/media/invoice.pdf",
  thumbnail_url: null,
  language: null,
};

function show(value: unknown) {
  return render(
    <MemoryRouter>
      <FileDisplay field={schemaField("attachment", "file", "file")} value={value} badges={undefined} />
    </MemoryRouter>,
  );
}

describe("a stored file on a record", () => {
  it("says what it is and how big it is", () => {
    show(descriptor);
    expect(screen.getByText("application/pdf, 2 KB")).toBeInTheDocument();
  });

  it("says only what it is when the server has no size for it: no invented '0 B'", () => {
    // A file stored before the storage plugin was installed has no `media_file` row, so the server sends `size: null`.
    show({ ...descriptor, size: null });
    expect(screen.getByText("application/pdf")).toBeInTheDocument();
    expect(screen.queryByText(/\bB\b/)).not.toBeInTheDocument();
  });
});
