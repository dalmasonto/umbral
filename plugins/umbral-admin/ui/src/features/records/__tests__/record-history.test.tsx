import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import type { HistoryEntry, HistoryPage } from "@/lib/api-types";
import { bootstrapPayload, envelope, json, modelSchema, postServer, recordDoc, renderApp } from "@/__tests__/harness";

const DOC = "/staff/api/models/post/1";
const HISTORY = `${DOC}/history`;
const preview = ["/staff/app/models/post?record=1"];

const entry = (id: number, over: Partial<HistoryEntry> = {}): HistoryEntry => ({
  id,
  action: "update",
  summary: `updated Post #1 (via api) ${id}`,
  at: "2026-12-20T09:14:07+03:00",
  actor: { id: 3, table: "auth_user", label: "Dalmas Ogembo" },
  ...over,
});
const pageOf = (entries: HistoryEntry[], total = entries.length, page = 1, pageSize = 5): HistoryPage => ({
  table: "post",
  id: "1",
  entries,
  page: { page, page_size: pageSize, total, total_pages: Math.max(1, Math.ceil(total / pageSize)) },
});

/** A record whose history answers per request: `answer` gets the query and decides. */
function server(answer: (query: URLSearchParams) => Response, capabilities = { audit_log: false, system: false }, audited = false) {
  const api = postServer(undefined, modelSchema({ label_singular: "Post", audited }));
  api.handlers["GET /staff/api/bootstrap"] = () => json(200, bootstrapPayload({ capabilities }));
  api.handlers[`GET ${DOC}`] = () => json(200, recordDoc());
  api.handlers[`GET ${HISTORY}`] = (request) => answer(new URL(request.url).searchParams);
  return api;
}
const historyRequests = (api: ReturnType<typeof server>) => api.requests.filter((r) => new URL(r.url).pathname === HISTORY).map((r) => new URL(r.url).searchParams);
const sheet = () => screen.findByRole("dialog");

beforeEach(() => window.localStorage.clear());

describe("the History block in a record's preview", () => {
  it("shows the newest changes, each with when, who and what, and the actor is a link", async () => {
    const api = server(() => json(200, pageOf([entry(2), entry(1, { summary: "created Post #1 (via api)" })], 2)));
    renderApp({ api, entries: preview });
    const dialog = await sheet();
    const block = (await within(dialog).findByRole("heading", { name: "History" })).closest("section")!;

    expect(await within(block).findByText("updated Post #1 (via api) 2")).toBeInTheDocument();
    expect(within(block).getByText("created Post #1 (via api)")).toBeInTheDocument();
    expect(within(block).getAllByRole("link", { name: "Dalmas Ogembo" })[0]).toHaveAttribute("href", "/staff/app/models/auth_user?record=3");
    expect(within(block).getAllByRole("time")[0]).toHaveAttribute("datetime", "2026-12-20T06:14:07.000Z");
    // Only the newest few are asked for here.
    expect(historyRequests(api)[0]!.get("page_size")).toBe("5");
  });

  it("says who it was when it was nobody, and when the viewer may not see users, with the lock and never a bare id", async () => {
    const api = server(() =>
      json(200, pageOf([entry(3, { actor: null, summary: "deleted Comment #4" }), entry(2, { actor: { id: 9, table: "auth_user", label: null } })], 2)),
    );
    renderApp({ api, entries: preview });
    const block = (await within(await sheet()).findByRole("heading", { name: "History" })).closest("section")!;

    await within(block).findByText("deleted Comment #4");
    expect(within(block).getByText("No user")).toBeInTheDocument();
    const restricted = within(block).getByText("Restricted");
    expect(restricted.closest("[title]")).toHaveAttribute("title", "You do not have permission to view this record.");
    expect(block).not.toHaveTextContent("#9");
  });

  it("a record nobody ever wrote to says so, rather than showing an empty box", async () => {
    renderApp({ api: server(() => json(200, pageOf([], 0))), entries: preview });
    const block = (await within(await sheet()).findByRole("heading", { name: "History" })).closest("section")!;
    expect(await within(block).findByText("No changes recorded for this record.")).toBeInTheDocument();
    expect(within(block).queryByRole("button", { name: /View all/ })).not.toBeInTheDocument();
  });

  it("a history that fails says so on its own, with a retry, and the record is still there", async () => {
    let calls = 0;
    const api = server(() => (++calls === 1 ? envelope(500, "internal", "boom") : json(200, pageOf([entry(1)], 1))));
    renderApp({ api, entries: preview });
    const dialog = await sheet();
    expect(await within(dialog).findByText("The history could not be loaded")).toBeInTheDocument();
    // The preview itself is unaffected.
    expect(within(dialog).getByText("1,200")).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: /try again/i }));
    expect(await within(dialog).findByText("updated Post #1 (via api) 1")).toBeInTheDocument();
  });

  it("'Open in audit log' is offered only to someone who may read the audit log, and opens on this record", async () => {
    const first = renderApp({ api: server(() => json(200, pageOf([entry(1)], 1)), { audit_log: false, system: false }, true), entries: preview });
    const dialog = await sheet();
    await within(dialog).findByText("updated Post #1 (via api) 1");
    expect(within(dialog).queryByRole("link", { name: "Open in audit log" })).not.toBeInTheDocument();
    first.unmount();

    renderApp({ api: server(() => json(200, pageOf([entry(1)], 1)), { audit_log: true, system: false }, true), entries: preview });
    const link = await within(await sheet()).findByRole("link", { name: "Open in audit log" });
    expect(link).toHaveAttribute("href", "/staff/app/system/audit?model=post&row=1");
  });

  it("is not offered for a model that is not audited: the Audit log page reads the audit store, which holds audited models alone, so it would open on nothing", async () => {
    // The sheet's own History (the admin's write log) is there for every model; only the link to the other store goes.
    const caps = { audit_log: true, system: false };
    const first = renderApp({ api: server(() => json(200, pageOf([entry(1)], 1)), caps, false), entries: preview });
    const dialog = await sheet();
    await within(dialog).findByText("updated Post #1 (via api) 1");
    expect(within(dialog).getByRole("heading", { name: "History" })).toBeInTheDocument();
    expect(within(dialog).queryByRole("link", { name: "Open in audit log" })).not.toBeInTheDocument();
    first.unmount();

    // Nor from the full history of the record.
    renderApp({ api: server(() => json(200, pageOf([entry(1)], 1)), caps, false), entries: ["/staff/app/models/post?record=1&mode=history"] });
    await within(await sheet()).findByRole("heading", { name: /All changes/ });
    expect(within(await sheet()).queryByRole("link", { name: "Open in audit log" })).not.toBeInTheDocument();
  });
});

describe("all of a record's changes", () => {
  const many = (query: URLSearchParams) => {
    const page = Number(query.get("page") ?? 1);
    const size = Number(query.get("page_size") ?? 25);
    const all = Array.from({ length: 60 }, (_, i) => entry(60 - i, { summary: `change ${60 - i}` }));
    return json(200, pageOf(all.slice((page - 1) * size, page * size), 60, page, size));
  };

  it("'View all N changes' opens the full history inside the sheet, paged, and the address says so", async () => {
    const api = server(many);
    const { router } = renderApp({ api, entries: preview });
    const dialog = await sheet();
    await userEvent.click(await within(dialog).findByRole("button", { name: "View all 60 changes" }));

    expect(router.state.location.search).toBe("?record=1&mode=history");
    expect(await within(dialog).findByText("change 60")).toBeInTheDocument();
    expect(within(dialog).getByText("Showing 1–25 of 60")).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: /next/i }));
    expect(await within(dialog).findByText("change 35")).toBeInTheDocument();
    await waitFor(() => expect(historyRequests(api).at(-1)!.get("page")).toBe("2"));

    // The way back is the record.
    await userEvent.click(within(dialog).getByRole("button", { name: "Back to record" }));
    await waitFor(() => expect(router.state.location.search).toBe("?record=1"));
  });

  it("a link straight to the history opens it, and the sheet's own History button leads there too", async () => {
    const api = server(many);
    const { router } = renderApp({ api, entries: preview });
    const dialog = await sheet();
    await userEvent.click(await within(dialog).findByRole("button", { name: "History" }));
    expect(router.state.location.search).toBe("?record=1&mode=history");
    expect(await within(dialog).findByText("change 60")).toBeInTheDocument();
  });

  it("page sizes stop at what the endpoint takes", async () => {
    renderApp({ api: server(many), entries: ["/staff/app/models/post?record=1&mode=history"] });
    const dialog = await sheet();
    await within(dialog).findByText("change 60");
    await userEvent.click(within(dialog).getByRole("combobox", { name: "Rows per page" }));
    expect(screen.queryByRole("option", { name: "200" })).not.toBeInTheDocument();
    expect(screen.getByRole("option", { name: "100" })).toBeInTheDocument();
  });
});
