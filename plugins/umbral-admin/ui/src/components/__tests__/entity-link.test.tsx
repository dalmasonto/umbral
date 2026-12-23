import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { describe, expect, it } from "vitest";
import { EntityLink, RecordLink } from "../entity-link";

// The starting location must sit under the basename, or React Router renders nothing at all.
const at = (ui: React.ReactNode) =>
  render(
    <MemoryRouter basename="/staff/app" initialEntries={["/staff/app/"]}>
      {ui}
    </MemoryRouter>,
  );

describe("EntityLink", () => {
  it("links a model to its list, under the configured admin base", () => {
    at(<EntityLink to={{ kind: "model", table: "post" }}>Posts</EntityLink>);
    expect(screen.getByRole("link", { name: "Posts" })).toHaveAttribute("href", "/staff/app/models/post");
  });

  it("links a record to its Sheet over the model's list", () => {
    at(<EntityLink to={{ kind: "record", table: "post", id: 7 }}>Hello</EntityLink>);
    expect(screen.getByRole("link", { name: "Hello" })).toHaveAttribute("href", "/staff/app/models/post?record=7");
  });

  it("links a custom view", () => {
    at(<EntityLink to={{ kind: "view", path: "reports/sales" }}>Sales</EntityLink>);
    expect(screen.getByRole("link", { name: "Sales" })).toHaveAttribute("href", "/staff/app/views/reports/sales");
  });

  it("shows a deleted record as a clear state, not a dead link", () => {
    at(<EntityLink to={{ kind: "record", table: "post", id: 7 }} deleted>Hello</EntityLink>);
    expect(screen.queryByRole("link")).not.toBeInTheDocument();
    expect(screen.getByText("Hello")).toBeInTheDocument();
    expect(screen.getByText("deleted")).toBeInTheDocument();
  });
});

describe("RecordLink", () => {
  it("uses the server's label", () => {
    at(<RecordLink record={{ table: "post", id: 7, label: "Hello world" }} />);
    expect(screen.getByRole("link", { name: "Hello world" })).toBeInTheDocument();
  });

  it("falls back to `table #id` when the record has no label", () => {
    at(<RecordLink record={{ table: "post", id: 7, label: "" }} />);
    expect(screen.getByRole("link", { name: "post #7" })).toHaveAttribute("href", "/staff/app/models/post?record=7");
  });
});
