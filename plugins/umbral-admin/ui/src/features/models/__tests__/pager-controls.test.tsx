import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { setNarrowViewport } from "@/__tests__/harness";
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

// Numbered buttons need room ("Previous 1 2 3 4 5 … 8 Next" is 437px, wider than a phone), so under `sm` the pager is Previous, "Page 1 of 8" and Next (PG1).
describe("the pager on a phone", () => {
  let restore: (() => void) | undefined;
  afterEach(() => restore?.());

  it("is Previous, \"Page 3 of 8\" and Next: no numbered buttons, and the two icon buttons keep their names and still page", async () => {
    restore = setNarrowViewport();
    const onPage = vi.fn();
    render(<Pager page={3} pageSize={25} total={192} totalPages={8} onPage={onPage} onPageSize={() => {}} />);
    expect(screen.getByText("Page 3 of 8")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Page \d/ })).not.toBeInTheDocument();
    expect(screen.queryByText("Previous")).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Next page" }));
    await userEvent.click(screen.getByRole("button", { name: "Previous page" }));
    expect(onPage.mock.calls).toEqual([[4], [2]]);
  });

  it("disables Previous on the first page and Next on the last, as the wide pager does", () => {
    restore = setNarrowViewport();
    const { rerender } = render(<Pager page={1} pageSize={25} total={192} totalPages={8} onPage={() => {}} onPageSize={() => {}} />);
    expect(screen.getByRole("button", { name: "Previous page" })).toBeDisabled();
    rerender(<Pager page={8} pageSize={25} total={192} totalPages={8} onPage={() => {}} onPageSize={() => {}} />);
    expect(screen.getByRole("button", { name: "Next page" })).toBeDisabled();
    expect(screen.getByText("Page 8 of 8")).toBeInTheDocument();
  });

  it("control: on a wide window it is unchanged, with its numbered buttons and no \"Page 3 of 8\" text", () => {
    render(<Pager page={3} pageSize={25} total={192} totalPages={8} onPage={() => {}} onPageSize={() => {}} />);
    expect(screen.getByRole("button", { name: "Page 3" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByText("Previous")).toBeInTheDocument();
    expect(screen.queryByText("Page 3 of 8")).not.toBeInTheDocument();
  });
});
