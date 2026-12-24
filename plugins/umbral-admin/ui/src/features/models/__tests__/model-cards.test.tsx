import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { ModelAction } from "@/lib/api-types";
import { json, modelSchema, postServer, recordDoc, renderApp, setNarrowViewport } from "@/__tests__/harness";

const action = (key: string, label: string): ModelAction => ({ key, label, icon: null, variant: "default", scope: "row", confirm: null, requires_confirm: false, permission: null, builtin: true });

let restore: () => void;
beforeEach(() => {
  window.localStorage.clear();
  restore = setNarrowViewport();
});
afterEach(() => restore());

// Tick boxes are drawn only when some action applies to several rows (MF4): the server always sends the built-in Delete for a model that can be edited.
const bulkDelete: ModelAction = { ...action("delete", "Delete"), scope: "both", variant: "danger" };
const server = () => {
  const api = postServer(undefined, modelSchema({ label_singular: "Post", actions: [action("view", "Open"), action("edit", "Edit"), bulkDelete] }));
  api.handlers["GET /staff/api/models/post/1"] = () => json(200, recordDoc());
  return api;
};

describe("the list on a narrow screen", () => {
  it("is a card per row instead of a table, with the same title, badge and details", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post"] });
    const cards = await screen.findByRole("list", { name: "Posts" });

    expect(screen.queryByRole("table")).not.toBeInTheDocument();
    const first = within(cards).getByRole("listitem", { name: "Hello world" });
    expect(within(first).getByRole("link", { name: "Hello world" })).toHaveAttribute("href", "/staff/app/models/post?record=1");
    // The status as a badge, and the "Published" column's label among the details.
    expect(within(first).getAllByText("Published")).toHaveLength(2);
    // Details: the other columns, labelled, minus the badge.
    expect(within(first).getByText("Views")).toBeInTheDocument();
    expect(within(first).getByText("1,200")).toBeInTheDocument();
    expect(within(first).getByRole("link", { name: "Ada" })).toBeInTheDocument();
  });

  it("selects with the same checkbox, and select-all-on-page works from the header", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post"] });
    const cards = await screen.findByRole("list", { name: "Posts" });

    await userEvent.click(within(cards).getByRole("checkbox", { name: "Select Hello world" }));
    expect(await screen.findByRole("toolbar")).toHaveTextContent("1 selected");
    await userEvent.click(screen.getByRole("checkbox", { name: "Select all rows on this page" }));
    expect(screen.getByRole("toolbar")).toHaveTextContent("2 selected");
  });

  it("tapping a card opens the record's Sheet, and the menu on the card does not", async () => {
    const { router } = renderApp({ api: server(), entries: ["/staff/app/models/post"] });
    const cards = await screen.findByRole("list", { name: "Posts" });

    await userEvent.click(within(cards).getByRole("button", { name: "Actions for Hello world" }));
    await userEvent.keyboard("{Escape}");
    expect(router.state.location.search).toBe("");

    await userEvent.click(within(cards).getByText("1,200"));
    await waitFor(() => expect(router.state.location.search).toBe("?record=1"));
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
  });
});
