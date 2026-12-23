import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ApiError } from "@/lib/api";
import { QueryBoundary } from "../query-boundary";
import { EmptyState, ErrorState, LoadingState } from "../states";

const apiError = (code: string, message: string, status = 500) => new ApiError({ status, code, message });

describe("states", () => {
  it("loading is announced to assistive tech", () => {
    render(<LoadingState label="Loading posts" />);
    const status = screen.getByRole("status");
    expect(status).toHaveAttribute("aria-busy", "true");
    expect(status).toHaveTextContent("Loading posts…");
  });

  it("empty explains itself and can offer the next step", () => {
    render(<EmptyState title="No posts yet" description="Create the first one." action={<button>New post</button>} />);
    expect(screen.getByText("No posts yet")).toBeInTheDocument();
    expect(screen.getByText("Create the first one.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "New post" })).toBeInTheDocument();
  });

  it("a 403 is its own screen, with no retry (retrying cannot help)", () => {
    render(<ErrorState error={apiError("forbidden", "Missing blog.view_post.", 403)} onRetry={() => {}} />);
    expect(screen.getByRole("alert")).toHaveTextContent("You don't have access");
    expect(screen.getByText("Missing blog.view_post.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /try again/i })).not.toBeInTheDocument();
  });

  it("a 404 is its own screen", () => {
    render(<ErrorState error={apiError("not_found", "No such record.", 404)} />);
    expect(screen.getByRole("alert")).toHaveTextContent("Not found");
  });

  it("a network failure says so and retries on request", async () => {
    const onRetry = vi.fn();
    render(<ErrorState error={apiError("network_error", "Could not reach the server: Failed to fetch", 0)} onRetry={onRetry} />);
    expect(screen.getByRole("alert")).toHaveTextContent("Can't reach the server");
    await userEvent.click(screen.getByRole("button", { name: /try again/i }));
    expect(onRetry).toHaveBeenCalledTimes(1);
  });

  it("any other failure still shows its message", () => {
    render(<ErrorState error={new Error("boom")} />);
    expect(screen.getByRole("alert")).toHaveTextContent("Something went wrong");
    expect(screen.getByText("boom")).toBeInTheDocument();
  });
});

describe("QueryBoundary", () => {
  const base = { isPending: false, isError: false, error: null, data: undefined, refetch: vi.fn() };

  it("shows loading while the query is pending", () => {
    render(<QueryBoundary query={{ ...base, isPending: true }}>{() => <p>data</p>}</QueryBoundary>);
    expect(screen.getByRole("status")).toBeInTheDocument();
    expect(screen.queryByText("data")).not.toBeInTheDocument();
  });

  it("shows the error state, and retry refetches", async () => {
    const refetch = vi.fn();
    render(
      <QueryBoundary query={{ ...base, isError: true, error: apiError("internal", "Server error."), refetch }}>
        {() => <p>data</p>}
      </QueryBoundary>,
    );
    await userEvent.click(screen.getByRole("button", { name: /try again/i }));
    expect(refetch).toHaveBeenCalledTimes(1);
  });

  it("shows the empty state for empty data, the children otherwise", () => {
    const empty = <EmptyState title="No rows" />;
    const { rerender } = render(
      <QueryBoundary query={{ ...base, data: [] as number[] }} isEmpty={(d) => d.length === 0} empty={empty}>
        {(rows) => <p>{rows.length} rows</p>}
      </QueryBoundary>,
    );
    expect(screen.getByText("No rows")).toBeInTheDocument();

    rerender(
      <QueryBoundary query={{ ...base, data: [1, 2] }} isEmpty={(d) => d.length === 0} empty={empty}>
        {(rows) => <p>{rows.length} rows</p>}
      </QueryBoundary>,
    );
    expect(screen.getByText("2 rows")).toBeInTheDocument();
  });
});
