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

describe("a link on a record", () => {
  const link = { kind: "link" as const, url: "https://files.club.example/agreements/agreement-mbr-01042.pdf", host: "files.club.example" };
  const showLink = (value: unknown, kind: "file" | "image" = "file", locked = false) =>
    render(
      <MemoryRouter>
        <FileDisplay field={schemaField("attachment", kind, kind)} value={value} badges={undefined} locked={locked} />
      </MemoryRouter>,
    );

  it("is the row of a file with the link mark, the site and the rest of its address, and the one action, Open", () => {
    const { container } = showLink(link);
    // The text is the site from `host`, then the rest from `url`, cut in the middle: two spans, the last 20 characters never shrinking.
    const text = container.querySelector("[title='" + link.url + "']")!;
    expect(text.textContent).toBe("files.club.example/agreements/agreement-mbr-01042.pdf");
    expect(text.querySelectorAll("span")).toHaveLength(2);
    expect(text.querySelectorAll("span")[0]).toHaveClass("truncate");
    expect(text.querySelectorAll("span")[1]).toHaveClass("shrink-0");
    expect(text.querySelectorAll("span")[1]!.textContent).toHaveLength(20);
    expect(screen.getByText("Link to another site")).toBeInTheDocument();
    expect(container.querySelector("svg.lucide-link")).not.toBeNull();

    const open = screen.getByRole("link", { name: /Open/ });
    expect(open).toHaveAttribute("href", link.url);
    expect(open).toHaveAttribute("target", "_blank");
    expect(open.getAttribute("rel")).toContain("noopener");
    expect(open.getAttribute("rel")).toContain("noreferrer");
    // One action: where a stored file has Download.
    expect(screen.queryByRole("link", { name: /Download/ })).not.toBeInTheDocument();
    expect(screen.getAllByRole("link")).toHaveLength(1);
  });

  it("is never a picture, in an image field too: the tile keeps the link mark at the field's own 56px", () => {
    const { container } = showLink({ ...link, url: "https://cdn.club.example/members/dalmas.png", host: "cdn.club.example" }, "image");
    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector("svg.lucide-link")!.parentElement).toHaveClass("size-14");
  });

  it("on a row the viewer may not change there is no Open button, and the link itself opens it", () => {
    const { container } = showLink(link, "file", true);
    expect(screen.queryByRole("link", { name: /Open$/ })).not.toBeInTheDocument();
    const anchor = container.querySelector("a")!;
    expect(anchor).toHaveAttribute("href", link.url);
    expect(anchor.getAttribute("rel")).toContain("noopener");
    expect(container.querySelectorAll("a")).toHaveLength(1);
  });
});

describe("a stored value that is neither a file nor a link, on a record", () => {
  it("is text and only text: as stored, muted, with its reason under it, and no action, whatever it looks like", () => {
    const { container } = render(
      <MemoryRouter>
        <FileDisplay field={schemaField("photo", "image", "image")} value={{ kind: "invalid", value: "http://img.example.com/hedy.png" }} badges={undefined} />
      </MemoryRouter>,
    );
    expect(container.querySelector("[title='http://img.example.com/hedy.png']")!.textContent).toBe("http://img.example.com/hedy.png");
    expect(screen.getByText("Not a valid file or link.")).toBeInTheDocument();
    expect(container.querySelector("a, img, button")).toBeNull();
    expect(container.querySelector("svg.lucide-circle-alert")).not.toBeNull();
  });
});
