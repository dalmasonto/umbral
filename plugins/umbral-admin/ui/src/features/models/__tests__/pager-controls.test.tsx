import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Pager } from "@/features/models/pager";

const noop = () => {};

// The human's rule (2026-12-24): the table's paging controls are always drawn, even when every row fits on one page,
// so the footer keeps its shape and "Next" is found disabled rather than missing.
describe("the pager's controls", () => {
  it("are drawn for a single page, with Previous and Next disabled and page 1 current", () => {
    render(<Pager page={1} pageSize={25} total={3} totalPages={1} onPage={noop} onPageSize={noop} />);
    expect(screen.getByRole("button", { name: "Previous page" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Next page" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Page 1" })).toHaveAttribute("aria-current", "page");
  });

  it("are drawn for an empty list too", () => {
    render(<Pager page={1} pageSize={25} total={0} totalPages={0} onPage={noop} onPageSize={noop} />);
    expect(screen.getByRole("button", { name: "Next page" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Page 1" })).toBeInTheDocument();
  });

  it("enable Next when there is a second page", () => {
    render(<Pager page={1} pageSize={25} total={30} totalPages={2} onPage={noop} onPageSize={noop} />);
    expect(screen.getByRole("button", { name: "Next page" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Page 2" })).toBeInTheDocument();
  });
});
