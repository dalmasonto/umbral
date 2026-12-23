import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { StoredPicture } from "../stored-picture";

const mark = <span data-testid="mark">the image mark</span>;

describe("a stored picture that may not load", () => {
  it("is the picture while it is on its way and once it has loaded: the mark is never there before a failure", () => {
    render(<StoredPicture src="/media/a.png" alt="a" fallback={mark} />);
    expect(screen.getByRole("img", { name: "a" })).toHaveAttribute("src", "/media/a.png");
    expect(screen.queryByTestId("mark")).not.toBeInTheDocument();

    fireEvent.load(screen.getByRole("img", { name: "a" }));
    expect(screen.getByRole("img", { name: "a" })).toBeInTheDocument();
    expect(screen.queryByTestId("mark")).not.toBeInTheDocument();
  });

  it("shows the mark in its place when the browser says the picture cannot be loaded", () => {
    render(<StoredPicture src="/media/a.png" alt="a" fallback={mark} />);
    fireEvent.error(screen.getByRole("img", { name: "a" }));

    expect(screen.getByTestId("mark")).toBeInTheDocument();
    expect(screen.queryByRole("img", { name: "a" })).not.toBeInTheDocument();
  });

  it("tries a new address again: a replaced file is not judged by the old one's failure", () => {
    const { rerender } = render(<StoredPicture src="/media/a.png" alt="a" fallback={mark} />);
    fireEvent.error(screen.getByRole("img", { name: "a" }));
    expect(screen.getByTestId("mark")).toBeInTheDocument();

    rerender(<StoredPicture src="/media/b.png" alt="a" fallback={mark} />);
    expect(screen.getByRole("img", { name: "a" })).toHaveAttribute("src", "/media/b.png");
    expect(screen.queryByTestId("mark")).not.toBeInTheDocument();
  });

  it("keeps the mark for the same address across a redraw: it does not flicker back to a broken picture", () => {
    const { rerender } = render(<StoredPicture src="/media/a.png" alt="a" fallback={mark} />);
    fireEvent.error(screen.getByRole("img", { name: "a" }));
    rerender(<StoredPicture src="/media/a.png" alt="a" className="size-full" fallback={mark} />);

    expect(screen.getByTestId("mark")).toBeInTheDocument();
    expect(screen.queryByRole("img", { name: "a" })).not.toBeInTheDocument();
  });
});
