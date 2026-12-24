/**
 * W3: after a save is refused, focus goes to the first field that needs attention. It used to stay on Create or Save: the summary was
 * announced, but a keyboard user had to tab back up the whole form to find what it was about. Each test presses Save (so focus is on the
 * button), lets the form refuse, and reads `document.activeElement`.
 */
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import type { RecordDoc } from "@/lib/api-types";
import { envelope, json, modelSchema, postServer, recordDoc, renderApp } from "@/__tests__/harness";

const DOC = "/staff/api/models/post/1";
const edit = ["/staff/app/models/post?record=1&mode=edit"];
const create = ["/staff/app/models/post?mode=create"];

function server(refuse: () => Response, doc: RecordDoc = recordDoc()) {
  const api = postServer(undefined, modelSchema({ label_singular: "Post" }));
  api.handlers[`GET ${DOC}`] = () => json(200, doc);
  api.handlers[`PATCH ${DOC}`] = refuse;
  api.handlers["POST /staff/api/models/post"] = refuse;
  return api;
}
const refusing = (fields: Record<string, string[]>, nonField: string[] = []) => () => envelope(422, "validation_failed", "Some fields need attention.", { fields, non_field: nonField });
const writes = (api: ReturnType<typeof server>) => api.requests.filter((r) => r.method === "PATCH" || r.method === "POST");
const save = () => screen.getByRole("button", { name: "Save" });
const views = () => screen.findByLabelText(/^Views/);

beforeEach(() => window.localStorage.clear());

describe("after the server refuses a save", () => {
  it("focus goes to the field it names, not left on Save", async () => {
    renderApp({ api: server(refusing({ views: ["Views cannot be negative."] })), entries: edit });
    await userEvent.type(await views(), "5");
    await userEvent.click(save());
    await screen.findByText("Views cannot be negative.");
    await waitFor(() => expect(screen.getByLabelText(/^Views/)).toHaveFocus());
    expect(save()).not.toHaveFocus();
  });

  it("focus goes to the first refused field in the order the form is drawn, whichever the person edited", async () => {
    renderApp({ api: server(refusing({ views: ["Views cannot be negative."], title: ["A post with this title already exists."] })), entries: edit });
    await userEvent.type(await views(), "5");
    await userEvent.click(save());
    await screen.findByText("A post with this title already exists.");
    await waitFor(() => expect(screen.getByLabelText(/^Title/)).toHaveFocus());
  });

  it("a second refusal in a row brings focus back to the field, after the person pressed Save again", async () => {
    const api = server(refusing({ views: ["Views cannot be negative."] }));
    renderApp({ api, entries: edit });
    await userEvent.type(await views(), "5");
    await userEvent.click(save());
    await waitFor(() => expect(screen.getByLabelText(/^Views/)).toHaveFocus());
    await userEvent.click(save());
    await waitFor(() => expect(writes(api)).toHaveLength(2));
    await waitFor(() => expect(screen.getByLabelText(/^Views/)).toHaveFocus());
  });

  it("focus goes to the summary when what was refused belongs to no field", async () => {
    renderApp({ api: server(refusing({}, ["The whole post is inconsistent."])), entries: edit });
    await userEvent.type(await views(), "5");
    await userEvent.click(save());
    const summary = (await screen.findByText("The whole post is inconsistent.")).closest("[role=alert]");
    await waitFor(() => expect(summary).toHaveFocus());
  });

  it("a field wins over the summary when both are refused", async () => {
    renderApp({ api: server(refusing({ views: ["Views cannot be negative."] }, ["Also something general."])), entries: edit });
    await userEvent.type(await views(), "5");
    await userEvent.click(save());
    await screen.findByText("Also something general.");
    await waitFor(() => expect(screen.getByLabelText(/^Views/)).toHaveFocus());
  });

  it("a new record refused on Create sends focus to the field, not the button", async () => {
    renderApp({ api: server(refusing({ title: ["This field is required."] })), entries: create });
    await userEvent.type(await screen.findByLabelText(/^Views/), "3");
    await userEvent.click(screen.getByRole("button", { name: "Create" }));
    await screen.findByText("This field is required.");
    await waitFor(() => expect(screen.getByLabelText(/^Title/)).toHaveFocus());
  });

  it("an answer that is not a refusal (the server is down) leaves focus where it was", async () => {
    renderApp({ api: server(() => json(500, { error: { code: "server_error", message: "Boom." } })), entries: edit });
    await userEvent.type(await views(), "5");
    await userEvent.click(save());
    await screen.findByText(/Could not save/);
    expect(save()).toHaveFocus();
  });
});
