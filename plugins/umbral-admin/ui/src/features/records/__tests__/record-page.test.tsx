import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { json, modelSchema, postServer, recordDoc, renderApp } from "@/__tests__/harness";

const DOC = "/staff/api/models/post/1";

function server() {
  let current = recordDoc();
  const api = postServer(undefined, modelSchema({ label_singular: "Post" }));
  api.handlers[`GET ${DOC}`] = () => json(200, current);
  api.handlers[`PATCH ${DOC}`] = async (request) => {
    current = { ...current, record: { ...current.record, ...((await request.json()) as Record<string, unknown>) } };
    return json(200, current);
  };
  return api;
}

beforeEach(() => window.localStorage.clear());

describe("the full-page record", () => {
  it("is a deep link: the record on a page of its own, with a breadcrumb back to the list", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post/1"] });

    expect(await screen.findByRole("heading", { level: 1, name: "Hello world" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    const crumbs = screen.getByRole("navigation", { name: "breadcrumb" });
    expect(within(crumbs).getByRole("link", { name: "Posts" })).toHaveAttribute("href", "/staff/app/models/post");
    expect(within(crumbs).getByText("#1")).toBeInTheDocument();
  });

  it("the Sheet links to it", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post?record=1"] });
    const link = await screen.findByRole("link", { name: "Open full page" });
    expect(link).toHaveAttribute("href", "/staff/app/models/post/1");
  });

  it("edits and saves on the page, then returns to the record", async () => {
    const api = server();
    const { router } = renderApp({ api, entries: ["/staff/app/models/post/1?mode=edit"] });
    const title = await screen.findByLabelText(/^Title/);
    await userEvent.clear(title);
    await userEvent.type(title, "Renamed");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(router.state.location.pathname).toBe("/staff/app/models/post/1"));
    expect(router.state.location.search).toBe("");
    expect(await screen.findByText("Renamed")).toBeInTheDocument();
  });

  it("asks before a link takes you away from unsaved edits", async () => {
    const { router } = renderApp({ api: server(), entries: ["/staff/app/models/post/1?mode=edit"] });
    await userEvent.type(await screen.findByLabelText(/^Title/), " more");

    await userEvent.click(within(screen.getByRole("navigation", { name: "breadcrumb" })).getByRole("link", { name: "Posts" }));
    const ask = await screen.findByRole("alertdialog");
    expect(router.state.location.pathname).toBe("/staff/app/models/post/1");
    await userEvent.click(within(ask).getByRole("button", { name: "Discard changes" }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/staff/app/models/post"));
  });
});
