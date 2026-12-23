import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { envelope, json, listPayload, modelSchema, postServer, renderApp } from "@/__tests__/harness";

afterEach(() => window.localStorage.clear());

const refuse = (fields: Record<string, string[]>) => envelope(422, "validation_failed", "Fix the errors.", { fields });
/** A list that refuses any request that carries one of `bad`, and answers normally otherwise. */
const refusing = (bad: string, fields: Record<string, string[]>) => (query: URLSearchParams) => (query.has(bad) ? refuse(fields) : json(200, listPayload()));
const chipOf = (label: string) => screen.getByRole("button", { name: `Remove the ${label} filter` }).parentElement!;

describe("a filter the server refuses", () => {
  const entry = "/staff/app/models/post?filter_status[]=overdue&search=ada";

  it("is shown as refused, with no rows, so nothing can be selected or acted on under a false premise", async () => {
    const api = postServer(refusing("filter_status[]", { "filter_status[]": ["Unknown field."] }));
    renderApp({ api, entries: [entry] });

    await screen.findByText("The status filter was refused: Unknown field.");
    expect(screen.getByRole("alert")).toHaveTextContent("The status filter was refused: Unknown field.");
    expect(screen.getByText("No results")).toBeInTheDocument();
    // No table, no selection, no bulk bar: there is nothing to select.
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
    expect(screen.queryByRole("checkbox", { name: /Select all/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("toolbar")).not.toBeInTheDocument();
    // The chip stays, in the refused tone and with an icon, so the cause is on screen.
    expect(chipOf("Status")).toHaveClass("text-destructive");
  });

  it("'Clear filters' removes only the refused filter and keeps the search", async () => {
    const api = postServer(refusing("filter_status[]", { "filter_status[]": ["Unknown field."] }));
    const { router } = renderApp({ api, entries: [entry] });
    await userEvent.click(await screen.findByRole("button", { name: "Clear filters" }));

    await waitFor(() => expect(new URLSearchParams(router.state.location.search).has("filter_status[]")).toBe(false));
    expect(new URLSearchParams(router.state.location.search).get("search")).toBe("ada");
    expect(await screen.findByRole("table", { name: "Posts" })).toBeInTheDocument();
    expect(screen.queryByText("No results")).not.toBeInTheDocument();
  });

  it("is recognised whichever way the server spells the parameter", async () => {
    const api = postServer(refusing("filter_status[]", { filter_status: ["Unknown field."] }));
    renderApp({ api, entries: [entry] });
    expect(await screen.findByText("The status filter was refused: Unknown field.")).toBeInTheDocument();
  });

  it("only refuses what is in the address: a refusal about something else is an ordinary failure", async () => {
    const api = postServer(refusing("search", { "filter_other[]": ["Unknown field."] }));
    renderApp({ api, entries: [entry] });
    expect(await screen.findByText("Posts could not be loaded")).toBeInTheDocument();
    expect(screen.queryByText("No results")).not.toBeInTheDocument();
  });
});

describe("a sort or a search the server refuses", () => {
  it("a sort it cannot use says so and offers to reset it, keeping the filters and the search", async () => {
    const api = postServer(refusing("sort", { sort: ["Unknown field."] }));
    const { router } = renderApp({ api, entries: ["/staff/app/models/post?sort=ghost&order=desc&search=ada&filter_status[]=draft"] });

    expect(await screen.findByText("This list cannot be sorted by that field.")).toBeInTheDocument();
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Reset sorting" }));

    await waitFor(() => expect(new URLSearchParams(router.state.location.search).has("sort")).toBe(false));
    const after = new URLSearchParams(router.state.location.search);
    expect(after.has("order")).toBe(false);
    expect(after.get("search")).toBe("ada");
    expect(after.getAll("filter_status[]")).toEqual(["draft"]);
    expect(await screen.findByRole("table", { name: "Posts" })).toBeInTheDocument();
  });

  it("a search it cannot use says so and offers to clear it", async () => {
    const api = postServer(refusing("search", { search: ["This list has nothing to search."] }));
    const { router } = renderApp({ api, entries: ["/staff/app/models/post?search=ada&filter_status[]=draft"] });

    expect(await screen.findByText("This list cannot be searched.")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Clear the search" }));
    await waitFor(() => expect(new URLSearchParams(router.state.location.search).has("search")).toBe(false));
    expect(new URLSearchParams(router.state.location.search).getAll("filter_status[]")).toEqual(["draft"]);
    expect(await screen.findByRole("table", { name: "Posts" })).toBeInTheDocument();
  });

  it("when several parts are refused each has its own message and its own way out", async () => {
    const api = postServer(refusing("sort", { sort: ["Unknown field."], search: ["No."] }));
    renderApp({ api, entries: ["/staff/app/models/post?sort=ghost&search=ada"] });
    await screen.findByText("This list cannot be sorted by that field.");
    expect(screen.getByText("This list cannot be searched.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Reset sorting" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Clear the search" })).toBeInTheDocument();
  });
});

describe("the search box", () => {
  it("is drawn when the model has something to search", async () => {
    renderApp({ api: postServer(), entries: ["/staff/app/models/post"] });
    expect(await screen.findByRole("searchbox", { name: "Search this list" })).toBeInTheDocument();
  });

  it("is absent, not disabled, when the schema names nothing searchable", async () => {
    const base = modelSchema();
    const schema = modelSchema({
      list: { ...base.list, search_fields: [] },
      fields: base.fields.map((field) => ({ ...field, searchable: false })),
    });
    renderApp({ api: postServer(undefined, schema), entries: ["/staff/app/models/post"] });
    await screen.findByRole("table", { name: "Posts" });
    expect(screen.queryByRole("searchbox")).not.toBeInTheDocument();
    expect(screen.queryByPlaceholderText("Search…")).not.toBeInTheDocument();
    // The rest of the toolbar is unaffected.
    expect(screen.getByRole("button", { name: /^Filter/ })).toBeInTheDocument();
  });
});
