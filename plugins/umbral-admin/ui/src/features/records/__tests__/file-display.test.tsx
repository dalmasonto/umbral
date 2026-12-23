import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { describe, expect, it } from "vitest";
import { schemaField } from "@/__tests__/harness";
import type { FileDescriptor } from "@/lib/api-types";
import { FileDisplay } from "../fields/displays";

// A whole descriptor, as a record read sends it (typed, so a key the server adds cannot be forgotten here): without its `key`
// the display does not take the value for a stored file at all and draws the plain cell link instead.
const descriptor: FileDescriptor = {
  key: "files/invoice.pdf",
  filename: "invoice.pdf",
  size: 2048,
  mime: "application/pdf",
  preview_kind: "pdf",
  url: "/media/invoice.pdf",
  thumbnail_url: null,
  language: null,
  width: null,
  height: null,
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
    expect(screen.getByText("PDF, 2 KB")).toBeInTheDocument();
  });

  it("says only what it is when the server has no size for it: no invented '0 B'", () => {
    // A file stored before the storage plugin was installed has no `media_file` row, so the server sends `size: null`.
    show({ ...descriptor, size: null });
    expect(screen.getByText("PDF")).toBeInTheDocument();
    expect(screen.queryByText(/\bB\b/)).not.toBeInTheDocument();
  });
});

describe("a stored picture on a record that cannot be loaded", () => {
  const picture: FileDescriptor = { ...descriptor, key: "uploads/logo.png", filename: "logo.png", mime: "image/png", preview_kind: "image", thumbnail_url: "/media/logo.thumb.png", url: "/media/logo.png" };
  const showImage = () =>
    render(
      <MemoryRouter>
        <FileDisplay field={schemaField("logo", "image", "image")} value={picture} badges={undefined} />
      </MemoryRouter>,
    );

  it("is the image mark in its 56px tile, and the card keeps its name, what it is and Download", () => {
    const view = showImage();
    // Still on its way: the picture is drawn and the mark is not.
    expect(view.container.querySelector("img")).toHaveAttribute("src", "/media/logo.thumb.png");
    expect(view.container.querySelector("svg.lucide-image")).toBeNull();

    fireEvent.error(view.container.querySelector("img")!);
    expect(view.container.querySelector("img")).toBeNull();
    expect(view.container.querySelector("a[aria-label='Open logo.png'] svg.lucide-image")).not.toBeNull();
    expect(screen.getByRole("link", { name: "logo.png" })).toHaveAttribute("href", "/media/logo.png");
    expect(screen.getByText("PNG, 2 KB")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: /Download/ })).toHaveAttribute("href", "/media/logo.png");
  });
});
