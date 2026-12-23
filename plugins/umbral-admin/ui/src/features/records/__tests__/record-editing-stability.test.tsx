import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { focusManager } from "@tanstack/react-query";
import { beforeEach, describe, expect, it } from "vitest";
import type { RecordDoc } from "@/lib/api-types";
import { json, modelSchema, postServer, recordDoc, renderApp } from "@/__tests__/harness";

const DOC = "/staff/api/models/post/1";
const edit = ["/staff/app/models/post?record=1&mode=edit"];

/** A server that keeps the record, so a save changes it and a later read shows the change; `current` can also be changed behind the form's back. */
function server() {
  const state = { current: recordDoc() as RecordDoc, bodies: [] as Array<Record<string, unknown>> };
  const api = postServer(undefined, modelSchema({ label_singular: "Post" }));
  api.handlers[`GET ${DOC}`] = () => json(200, state.current);
  api.handlers[`PATCH ${DOC}`] = async (request) => {
    const body = (await request.clone().json()) as Record<string, unknown>;
    // The server keeps what it was sent, so a test reads that rather than racing the request's own body.
    state.bodies.push(body);
    state.current = { ...state.current, record: { ...state.current.record, ...body } };
    return json(200, state.current);
  };
  return { api, state };
}
const reads = (api: ReturnType<typeof server>["api"]) => api.requests.filter((r) => r.method === "GET" && new URL(r.url).pathname === DOC).length;
/** The browser tab losing and regaining focus: the record is read again in the background. */
const refocus = async () => {
  await act(async () => {
    focusManager.setFocused(false);
    focusManager.setFocused(true);
  });
};

beforeEach(() => window.localStorage.clear());

describe("a form being edited while the record is read again", () => {
  it("keeps what is being typed when the window regains focus", async () => {
    const { api } = server();
    renderApp({ api, entries: edit });
    const title = await screen.findByLabelText(/^Title/);
    await userEvent.type(title, " more");

    const before = reads(api);
    await refocus();
    await waitFor(() => expect(reads(api)).toBeGreaterThan(before));
    await new Promise((resolve) => setTimeout(resolve, 200));

    expect(screen.getByLabelText(/^Title/)).toHaveValue("Hello world more");
    expect(screen.getByRole("status")).toHaveTextContent("Unsaved changes");
  });

  it("never writes back a stale copy of a field someone else changed meanwhile: only what this form changed is sent", async () => {
    const { api, state } = server();
    renderApp({ api, entries: edit });
    const views = await screen.findByLabelText(/^Views/);
    await userEvent.clear(views);
    await userEvent.type(views, "5");

    // Someone else renames the post while this form is open; the form reads the record again.
    state.current = { ...state.current, label: "Renamed elsewhere", record: { ...state.current.record, title: "Renamed elsewhere" } };
    const before = reads(api);
    await refocus();
    await waitFor(() => expect(reads(api)).toBeGreaterThan(before));
    await new Promise((resolve) => setTimeout(resolve, 200));

    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(state.bodies).toHaveLength(1));
    // Only the views the person changed. The title they never touched is not sent, so the rename survives.
    expect(state.bodies[0]).toEqual({ views: 5 });
    expect(state.current.record["title"]).toBe("Renamed elsewhere");
  });
});

describe("Save and continue editing", () => {
  it("carries on from what the server saved: nothing is unsaved, and the next save sends only the next change", async () => {
    const { api, state } = server();
    renderApp({ api, entries: edit });
    const title = await screen.findByLabelText(/^Title/);
    await userEvent.type(title, "!");

    await userEvent.click(screen.getByRole("button", { name: "More save options" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Save and continue editing" }));
    await screen.findByText("Saved.");

    await waitFor(() => expect(screen.queryByRole("status")).not.toBeInTheDocument());
    expect(screen.getByLabelText(/^Title/)).toHaveValue("Hello world!");
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();

    const views = screen.getByLabelText(/^Views/);
    await userEvent.clear(views);
    await userEvent.type(views, "7");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(state.bodies).toHaveLength(2));
    expect(state.bodies).toEqual([{ title: "Hello world!" }, { views: 7 }]);
  });
});
