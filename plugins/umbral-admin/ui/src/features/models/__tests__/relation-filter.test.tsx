import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import type { Facet } from "@/lib/api-types";
import { envelope, json, listPayload, listRequests, postServer, renderApp } from "@/__tests__/harness";

afterEach(() => window.localStorage.clear());

const AUTHORS = [
  { value: 7, label: "Ada" },
  { value: 9, label: "Grace" },
  { value: 11, label: "Margaret" },
];
const authorFacet: Facet = { field: "author", label: "Author", type: "fk", relation: { table: "authors" } };

/** A list with an author filter, the options the server would search, and the authors' own records for their labels. */
function server(options: { hasMore?: boolean; failOptions?: boolean; readable?: boolean; gone?: number[] } = {}) {
  const base = listPayload();
  const api = postServer(() => json(200, listPayload({ facets: [...base.facets, authorFacet] })));
  api.handlers["GET /staff/api/models/post/author/options"] = (request) => {
    if (options.failOptions) return envelope(500, "internal_error", "Boom.");
    const search = (new URL(request.url).searchParams.get("search") ?? "").toLowerCase();
    return json(200, { items: AUTHORS.filter((author) => author.label.toLowerCase().includes(search)), page: 1, has_more: options.hasMore ?? false });
  };
  // The names of ids already chosen, in one request: an id with no row is left out, and a viewer who may not view the
  // related model is refused.
  api.handlers["GET /staff/api/models/post/author/options/resolve"] = (request) => {
    if (options.readable === false) return envelope(403, "forbidden", "You may not view authors.");
    const asked = new URL(request.url).searchParams.getAll("ids[]");
    const items = AUTHORS.filter((author) => asked.includes(String(author.value)) && !options.gone?.includes(author.value));
    return json(200, { items });
  };
  return api;
}
const optionRequests = (api: ReturnType<typeof server>) =>
  api.requests.filter((r) => new URL(r.url).pathname === "/staff/api/models/post/author/options").map((r) => new URL(r.url).searchParams);
const open = ["/staff/app/models/post"];
const openMenu = async () => {
  await screen.findByRole("table", { name: "Posts" });
  await userEvent.click(screen.getByRole("button", { name: /^Filter/ }));
};

const searched = (api: ReturnType<typeof server>) => api.requests.filter((r) => r.method === "GET" && new URL(r.url).pathname === "/staff/api/models/post");
const menu = () => within(screen.getByRole("dialog"));
const urlFilters = (router: { state: { location: { search: string } } }, field: string) => new URLSearchParams(router.state.location.search).getAll(`filter_${field}[]`);

describe("filtering a list by related records", () => {
  it("offers the related records, searched on the server, never loaded all at once", async () => {
    const api = server();
    renderApp({ api, entries: open });
    await openMenu();

    expect(await menu().findByRole("checkbox", { name: "Ada" })).toBeInTheDocument();
    expect(menu().getByRole("checkbox", { name: "Grace" })).toBeInTheDocument();

    await userEvent.type(menu().getByRole("searchbox", { name: "Search author" }), "gra");
    await waitFor(() => expect(optionRequests(api).at(-1)!.get("search")).toBe("gra"));
    await waitFor(() => expect(menu().queryByRole("checkbox", { name: "Ada" })).not.toBeInTheDocument());
    expect(menu().getByRole("checkbox", { name: "Grace" })).toBeInTheDocument();
  });

  it("choosing one filters the list by its id, one parameter per value, and the chip names the record, not its id", async () => {
    const api = server();
    const { router } = renderApp({ api, entries: open });
    await openMenu();
    await userEvent.click(await menu().findByRole("checkbox", { name: "Grace" }));

    await waitFor(() => expect(listRequests(api).at(-1)!.getAll("filter_author[]")).toEqual(["9"]));
    expect(urlFilters(router, "author")).toEqual(["9"]);
    const chip = await screen.findByRole("button", { name: "Remove the Author filter" });
    await waitFor(() => expect(chip.parentElement).toHaveTextContent("AuthorGrace"));
  });

  it("several can be chosen: the server keeps rows that point at any, each id its own parameter, the chosen ones pinned at the top", async () => {
    const api = server();
    const { router } = renderApp({ api, entries: ["/staff/app/models/post?filter_author[]=9"] });
    await openMenu();

    const chosen = await menu().findByRole("checkbox", { name: "Grace" });
    expect(chosen).toBeChecked();
    const authors = within(menu().getByRole("group", { name: "Author" }));
    expect(authors.getAllByRole("checkbox")[0]).toBe(chosen);
    // It is not offered twice.
    expect(menu().getAllByRole("checkbox", { name: "Grace" })).toHaveLength(1);

    await userEvent.click(menu().getByRole("checkbox", { name: "Ada" }));
    await waitFor(() => expect(urlFilters(router, "author")).toEqual(["9", "7"]));
    await waitFor(() => expect(listRequests(api).at(-1)!.getAll("filter_author[]")).toEqual(["9", "7"]));
    expect(listRequests(api).at(-1)!.has("filter_author")).toBe(false);
    await waitFor(() => expect(screen.getByRole("button", { name: "Remove the Author filter" }).parentElement).toHaveTextContent("AuthorGrace, Ada"));

    // Unticking a chosen one removes just that one.
    await userEvent.click(menu().getByRole("checkbox", { name: "Grace" }));
    await waitFor(() => expect(urlFilters(router, "author")).toEqual(["7"]));
  });

  it("names up to two in the chip, then +N with the rest on hover", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post?filter_author[]=7&filter_author[]=9&filter_author[]=11"] });
    const chip = await screen.findByRole("button", { name: "Remove the Author filter" });
    await waitFor(() => expect(chip.parentElement).toHaveTextContent("AuthorAda, Grace+1"));
    expect(within(chip.parentElement!).getByText("+1")).toHaveAttribute("title", "Margaret");
  });

  it("'Clear author' removes only that filter", async () => {
    const { router } = renderApp({ api: server(), entries: ["/staff/app/models/post?filter_author[]=9&filter_status[]=draft"] });
    await openMenu();
    await userEvent.click(await menu().findByRole("button", { name: "Clear author" }));

    await waitFor(() => expect(urlFilters(router, "author")).toEqual([]));
    expect(new URLSearchParams(router.state.location.search).getAll("filter_status[]")).toEqual(["draft"]);
  });

  it("a link in an older spelling still filters, and is written back in the canonical one", async () => {
    const api = server();
    const { router } = renderApp({ api, entries: ["/staff/app/models/post?filter_author=7"] });
    const chip = await screen.findByRole("button", { name: "Remove the Author filter" });
    await waitFor(() => expect(chip.parentElement).toHaveTextContent("AuthorAda"));
    await waitFor(() => expect(listRequests(api).at(-1)!.getAll("filter_author[]")).toEqual(["7"]));
    // Changing another filter rewrites the address in the canonical form.
    await openMenu();
    await userEvent.click(await menu().findByRole("checkbox", { name: /Draft/ }));
    await waitFor(() => expect(urlFilters(router, "author")).toEqual(["7"]));
  });

  it("a record the viewer may not read is 'Restricted' with a lock, never a bare id; the filter still applies and can be removed", async () => {
    const api = server({ readable: false });
    renderApp({ api, entries: ["/staff/app/models/post?filter_author[]=7"] });
    const chip = await screen.findByRole("button", { name: "Remove the Author filter" });
    await waitFor(() => expect(chip.parentElement).toHaveTextContent("AuthorRestricted"));
    expect(chip.parentElement).not.toHaveTextContent("#7");
    expect(within(chip.parentElement!).getByText("Restricted").closest("span[title]")).toHaveAttribute("title", "You do not have permission to view this record.");
    await waitFor(() => expect(listRequests(api).at(-1)!.getAll("filter_author[]")).toEqual(["7"]));
    expect(searched(api).length).toBeGreaterThan(0);
  });

  it("names every chosen record in ONE request, with each id its own parameter", async () => {
    const api = server();
    renderApp({ api, entries: ["/staff/app/models/post?filter_author[]=7&filter_author[]=9&filter_author[]=11"] });
    const chip = await screen.findByRole("button", { name: "Remove the Author filter" });
    await waitFor(() => expect(chip.parentElement).toHaveTextContent("AuthorAda, Grace+1"));
    const resolves = api.requests.filter((r) => new URL(r.url).pathname === "/staff/api/models/post/author/options/resolve");
    expect(resolves).toHaveLength(1);
    expect(new URL(resolves[0]!.url).searchParams.getAll("ids[]")).toEqual(["7", "9", "11"]);
  });

  it("a record that no longer exists says so rather than showing a number", async () => {
    renderApp({ api: server({ gone: [7] }), entries: ["/staff/app/models/post?filter_author[]=7"] });
    const chip = await screen.findByRole("button", { name: "Remove the Author filter" });
    await waitFor(() => expect(chip.parentElement).toHaveTextContent("AuthorNot found"));
  });

  it("says when more records match than are listed, and when the choices could not be loaded", async () => {
    const first = renderApp({ api: server({ hasMore: true }), entries: open });
    await openMenu();
    expect(await screen.findByText("More match: type to narrow the list.")).toBeInTheDocument();
    first.unmount();

    renderApp({ api: server({ failOptions: true }), entries: open });
    await openMenu();
    const popover = await screen.findByText("Could not load the choices.");
    expect(within(popover).getByRole("button", { name: "Retry" })).toBeInTheDocument();
  });
});
