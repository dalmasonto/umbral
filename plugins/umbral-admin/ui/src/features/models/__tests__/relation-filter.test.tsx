import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import type { Facet } from "@/lib/api-types";
import { envelope, json, listPayload, listRequests, postServer, recordDoc, renderApp } from "@/__tests__/harness";

afterEach(() => window.localStorage.clear());

const AUTHORS = [
  { value: 7, label: "Ada" },
  { value: 9, label: "Grace" },
  { value: 11, label: "Margaret" },
];
const authorFacet: Facet = { field: "author", label: "Author", type: "fk", relation: { table: "authors" } };

/** A list with an author filter, the options the server would search, and the authors' own records for their labels. */
function server(options: { hasMore?: boolean; failOptions?: boolean; readable?: boolean } = {}) {
  const base = listPayload();
  const api = postServer(() => json(200, listPayload({ facets: [...base.facets, authorFacet] })));
  api.handlers["GET /staff/api/models/post/author/options"] = (request) => {
    if (options.failOptions) return envelope(500, "internal_error", "Boom.");
    const search = (new URL(request.url).searchParams.get("search") ?? "").toLowerCase();
    return json(200, { items: AUTHORS.filter((author) => author.label.toLowerCase().includes(search)), page: 1, has_more: options.hasMore ?? false });
  };
  for (const author of AUTHORS) {
    api.handlers[`GET /staff/api/models/authors/${author.value}`] = () =>
      options.readable === false
        ? envelope(403, "forbidden", "You may not view authors.")
        : json(200, recordDoc({ table: "authors", label: author.label, link: { id: author.value, table: "authors", label: author.label }, record: { id: author.value, name: author.label } }));
  }
  return api;
}
const optionRequests = (api: ReturnType<typeof server>) =>
  api.requests.filter((r) => new URL(r.url).pathname === "/staff/api/models/post/author/options").map((r) => new URL(r.url).searchParams);
const open = ["/staff/app/models/post"];
const openMenu = async () => {
  await screen.findByRole("table", { name: "Posts" });
  await userEvent.click(screen.getByRole("button", { name: /^Filter/ }));
};

describe("filtering a list by a related record", () => {
  it("offers the related records, searched on the server, never loaded all at once", async () => {
    const api = server();
    renderApp({ api, entries: open });
    await openMenu();

    expect(await screen.findByRole("radio", { name: "Ada" })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "Grace" })).toBeInTheDocument();

    await userEvent.type(screen.getByRole("searchbox", { name: "Search author" }), "gra");
    await waitFor(() => expect(optionRequests(api).at(-1)!.get("search")).toBe("gra"));
    await waitFor(() => expect(screen.queryByRole("radio", { name: "Ada" })).not.toBeInTheDocument());
    expect(screen.getByRole("radio", { name: "Grace" })).toBeInTheDocument();
  });

  it("choosing one filters the list by its id and shows the chip with the record's name, not its id", async () => {
    const api = server();
    const { router } = renderApp({ api, entries: open });
    await openMenu();
    await userEvent.click(await screen.findByRole("radio", { name: "Grace" }));

    await waitFor(() => expect(listRequests(api).at(-1)!.get("filter_author")).toBe("9"));
    expect(router.state.location.search).toContain("filter_author=9");
    const chip = await screen.findByRole("button", { name: "Remove the Author filter" });
    await waitFor(() => expect(chip.parentElement).toHaveTextContent("AuthorGrace"));
  });

  it("choosing another replaces it: a list is of one author, and the chosen one stays at the top", async () => {
    const api = server();
    const { router } = renderApp({ api, entries: ["/staff/app/models/post?filter_author=9"] });
    await openMenu();

    const chosen = await screen.findByRole("radio", { name: "Grace" });
    expect(chosen).toBeChecked();
    // (The row-density switch is a radio group too, so look inside the menu.)
    expect(within(screen.getByRole("dialog")).getAllByRole("radio")[0]).toBe(chosen);
    // It is not offered twice.
    expect(screen.getAllByRole("radio", { name: "Grace" })).toHaveLength(1);

    await userEvent.click(screen.getByRole("radio", { name: "Ada" }));
    await waitFor(() => expect(router.state.location.search).toContain("filter_author=7"));
    expect(router.state.location.search).not.toContain("filter_author=9");
  });

  it("'Clear author' removes only that filter", async () => {
    const { router } = renderApp({ api: server(), entries: ["/staff/app/models/post?filter_author=9&filter_status=draft"] });
    await openMenu();
    await userEvent.click(await screen.findByRole("button", { name: "Clear author" }));

    await waitFor(() => expect(router.state.location.search).not.toContain("filter_author"));
    expect(router.state.location.search).toContain("filter_status=draft");
  });

  it("a link that arrives already filtered (a reverse relation) names the record in its chip", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post?filter_author=7"] });
    const chip = await screen.findByRole("button", { name: "Remove the Author filter" });
    await waitFor(() => expect(chip.parentElement).toHaveTextContent("AuthorAda"));
  });

  it("a record the viewer may not read still filters, and is named by its id rather than by a guess", async () => {
    renderApp({ api: server({ readable: false }), entries: ["/staff/app/models/post?filter_author=7"] });
    const chip = await screen.findByRole("button", { name: "Remove the Author filter" });
    await waitFor(() => expect(chip.parentElement).toHaveTextContent("Author#7"));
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
