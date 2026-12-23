import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import type { ModelSchema, PasswordOutcome } from "@/lib/api-types";
import { envelope, json, modelSchema, postServer, recordDoc, renderApp, schemaField } from "@/__tests__/harness";

const DOC = "/staff/api/models/post/1";
const edit = ["/staff/app/models/post?record=1&mode=edit"];
const preview = ["/staff/app/models/post?record=1"];

/** A model with a write-only password entry, as the schema answers it (gaps8 #78): the stored hash itself is not a field. */
function schemaWithPassword(password: Partial<ReturnType<typeof schemaField>> = {}): ModelSchema {
  return modelSchema({
    label_singular: "Post",
    password_field: "password_hash",
    fields: [
      schemaField("id", "integer", "number", { primary_key: true, readonly: true }),
      schemaField("title", "text", "text", { required: true }),
      schemaField("password", "text", "password", { write_only: true, ...password }),
    ],
  });
}

/**
 * A server that behaves like the pinned contract: the record never carries the password, a write that sets one
 * answers with what it did, and an empty password is refused.
 */
function passwordServer(outcome: PasswordOutcome | undefined, schema = schemaWithPassword()) {
  let current = recordDoc({ record: { id: 1, title: "Hello world" } });
  const api = postServer(undefined, schema);
  api.handlers[`GET ${DOC}`] = () => json(200, current);
  api.handlers[`PATCH ${DOC}`] = async (request) => {
    const body = (await request.clone().json()) as Record<string, unknown>;
    if (body["password"] === "") return envelope(422, "validation_failed", "Fix the errors.", { fields: { password: ["This field may not be blank."] } });
    if (body["password"] === "short") return envelope(422, "validation_failed", "Fix the errors.", { fields: { password: ["This password is too short.", "It must contain at least 8 characters."] } });
    const { password, ...rest } = body;
    current = { ...current, record: { ...current.record, ...rest } };
    return json(200, password !== undefined && outcome ? { ...current, password: outcome } : current);
  };
  api.handlers["POST /staff/api/models/post"] = async (request) => {
    const body = (await request.clone().json()) as Record<string, unknown>;
    const { password, ...rest } = body;
    const created = recordDoc({ label: "Brand new", link: { id: 9, table: "post", label: "Brand new" }, record: { id: 9, ...rest } });
    return json(201, password !== undefined && outcome ? { ...created, password: outcome } : created);
  };
  api.handlers["GET /staff/api/models/post/9"] = () => json(200, recordDoc({ label: "Brand new", record: { id: 9, title: "Brand new" } }));
  return api;
}
const patches = (api: ReturnType<typeof passwordServer>) => api.requests.filter((r) => r.method === "PATCH");
const toastOf = async (text: string) => {
  const message = await screen.findByText(text);
  return message.closest("[data-sonner-toast]") as HTMLElement;
};

beforeEach(() => window.localStorage.clear());

describe("changing a password on a saved record", () => {
  it("starts closed: it says the password is never shown, and loads no value and no input", async () => {
    renderApp({ api: passwordServer(undefined), entries: edit });

    expect(await screen.findByText("Hidden. It is never shown.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Change password" })).toBeInTheDocument();
    expect(document.querySelector('input[type="password"]')).toBeNull();
    // Nothing to save until something is changed, so the password being closed is not a pending change.
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
  });

  it("opens into a password input that can show what was typed, and typing it is an unsaved change", async () => {
    renderApp({ api: passwordServer(undefined), entries: edit });
    await userEvent.click(await screen.findByRole("button", { name: "Change password" }));

    const input = await screen.findByLabelText(/^Password/);
    expect(input).toHaveFocus();
    expect(input).toHaveAttribute("type", "password");
    expect(input).toHaveAttribute("autocomplete", "new-password");
    expect(screen.queryByRole("status")).not.toBeInTheDocument();

    await userEvent.type(input, "correct horse");
    expect(screen.getByRole("status")).toHaveTextContent("Unsaved changes");

    const show = screen.getByRole("button", { name: "Show password" });
    expect(show).toHaveAttribute("aria-pressed", "false");
    await userEvent.click(show);
    expect(input).toHaveAttribute("type", "text");
    expect(input).toHaveValue("correct horse");
    await userEvent.click(screen.getByRole("button", { name: "Hide password" }));
    expect(input).toHaveAttribute("type", "password");
  });

  it("Cancel closes it, throws away what was typed, and leaves nothing to save", async () => {
    const api = passwordServer(undefined);
    renderApp({ api, entries: edit });
    await userEvent.click(await screen.findByRole("button", { name: "Change password" }));
    await userEvent.type(await screen.findByLabelText(/^Password/), "oops");
    expect(screen.getByRole("status")).toHaveTextContent("Unsaved changes");

    await userEvent.click(screen.getByRole("button", { name: "Cancel changing password" }));
    expect(screen.getByText("Hidden. It is never shown.")).toBeInTheDocument();
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Change password" })).toHaveFocus();
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();

    // Opened again, it is empty, not what was discarded.
    await userEvent.click(screen.getByRole("button", { name: "Change password" }));
    expect(await screen.findByLabelText(/^Password/)).toHaveValue("");
    expect(patches(api)).toHaveLength(0);
  });

  it("sends only the password when only it changed, and says what ended, not what was meant to", async () => {
    const api = passwordServer({ changed: true, sessions_revoked: 3, tokens_revoked: 1 });
    renderApp({ api, entries: edit });
    await userEvent.click(await screen.findByRole("button", { name: "Change password" }));
    await userEvent.type(await screen.findByLabelText(/^Password/), "correct horse battery");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    const toast = await toastOf("Password changed. 3 sessions and 1 API token ended.");
    expect(toast).toHaveAttribute("data-type", "success");
    // The password is the whole change, so the generic "Saved." would only repeat it.
    expect(screen.queryByText("Saved.")).not.toBeInTheDocument();
    expect(patches(api)).toHaveLength(1);
    expect(await patches(api)[0]!.json()).toEqual({ password: "correct horse battery" });
  });

  it("changed along with another field: both are sent, and one toast reports the save and the password", async () => {
    const api = passwordServer({ changed: true, sessions_revoked: 2, tokens_revoked: 0 });
    renderApp({ api, entries: edit });
    const title = await screen.findByLabelText(/^Title/);
    await userEvent.clear(title);
    await userEvent.type(title, "Renamed");
    await userEvent.click(screen.getByRole("button", { name: "Change password" }));
    await userEvent.type(await screen.findByLabelText(/^Password/), "correct horse battery");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    const toast = await toastOf("Saved. Password changed. 2 sessions ended.");
    expect(toast).toHaveAttribute("data-type", "success");
    // One click, one toast: the save and the password are not two messages to read.
    expect(document.querySelectorAll("[data-sonner-toast]")).toHaveLength(1);
    expect(await patches(api)[0]!.json()).toEqual({ title: "Renamed", password: "correct horse battery" });
  });

  it("takes the tone of its most serious part: a save that left sessions alive is one warning that stays", async () => {
    const api = passwordServer({ changed: true, sessions_revoked: null });
    renderApp({ api, entries: edit });
    const title = await screen.findByLabelText(/^Title/);
    await userEvent.type(title, "!");
    await userEvent.click(screen.getByRole("button", { name: "Change password" }));
    await userEvent.type(await screen.findByLabelText(/^Password/), "correct horse battery");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    const toast = await toastOf("Saved. Password changed. Existing sessions were not ended.");
    expect(toast).toHaveAttribute("data-type", "warning");
    expect(toast.querySelector("[data-close-button]")).not.toBeNull();
    expect(document.querySelectorAll("[data-sonner-toast]")).toHaveLength(1);
  });

  it("never sends the password when it was opened and left empty", async () => {
    const api = passwordServer(undefined);
    renderApp({ api, entries: edit });
    const title = await screen.findByLabelText(/^Title/);
    await userEvent.click(screen.getByRole("button", { name: "Change password" }));
    await userEvent.clear(title);
    await userEvent.type(title, "Renamed");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("Saved.")).toBeInTheDocument();
    expect(await patches(api)[0]!.json()).toEqual({ title: "Renamed" });
    expect(screen.queryByText(/Password changed/)).not.toBeInTheDocument();
  });

  it("an edit that never opened the control sends no password", async () => {
    const api = passwordServer(undefined);
    renderApp({ api, entries: edit });
    const title = await screen.findByLabelText(/^Title/);
    await userEvent.type(title, " again");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("Saved.");
    expect(await patches(api)[0]!.json()).toEqual({ title: "Hello world again" });
  });

  it("a store that cannot end sessions is a warning that stays until it is dismissed", async () => {
    const api = passwordServer({ changed: true, sessions_revoked: null, tokens_revoked: 0 });
    renderApp({ api, entries: edit });
    await userEvent.click(await screen.findByRole("button", { name: "Change password" }));
    await userEvent.type(await screen.findByLabelText(/^Password/), "correct horse battery");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    const toast = await toastOf("Password changed. Existing sessions were not ended.");
    expect(toast).toHaveAttribute("data-type", "warning");
    // It has a way to be dismissed, and no timer that would take it away unread.
    const close = toast.querySelector("[data-close-button]");
    expect(close).not.toBeNull();
    await new Promise((resolve) => setTimeout(resolve, 4500));
    expect(screen.getByText("Password changed. Existing sessions were not ended.")).toBeInTheDocument();
    // The toast's own stylesheet makes it unclickable to userEvent in jsdom; the click itself is what is under test.
    fireEvent.click(close as HTMLElement);
    await waitFor(() => expect(screen.queryByText("Password changed. Existing sessions were not ended.")).not.toBeInTheDocument());
  });

  it("a model that is not the user model answers no counts, and the notice claims none", async () => {
    renderApp({ api: passwordServer({ changed: true }), entries: edit });
    await userEvent.click(await screen.findByRole("button", { name: "Change password" }));
    await userEvent.type(await screen.findByLabelText(/^Password/), "correct horse battery");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await toastOf("Password changed.")).toHaveAttribute("data-type", "success");
  });

  it("an answer that says nothing about the password claims nothing about it", async () => {
    renderApp({ api: passwordServer(undefined), entries: edit });
    await userEvent.click(await screen.findByRole("button", { name: "Change password" }));
    await userEvent.type(await screen.findByLabelText(/^Password/), "correct horse battery");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("Saved.")).toBeInTheDocument();
    expect(screen.queryByText(/Password changed/)).not.toBeInTheDocument();
  });

  it("a refused password is explained under the input, which stays open with what was typed", async () => {
    const api = passwordServer({ changed: true, sessions_revoked: 1 });
    renderApp({ api, entries: edit });
    await userEvent.click(await screen.findByRole("button", { name: "Change password" }));
    const input = await screen.findByLabelText(/^Password/);
    await userEvent.type(input, "short");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    const alert = await screen.findByText("This password is too short. It must contain at least 8 characters.");
    expect(alert).toHaveAttribute("role", "alert");
    expect(input).toHaveAttribute("aria-invalid", "true");
    expect(input).toHaveValue("short");
    expect(input.getAttribute("aria-describedby")).toContain(alert.id);

    // Fixing it clears the stale message and the save goes through.
    await userEvent.type(input, "er and longer");
    expect(screen.queryByText(/too short/)).not.toBeInTheDocument();
  });

  it("is not shown in the preview: the record has no value, and nothing stands in for one", async () => {
    renderApp({ api: passwordServer(undefined), entries: preview });
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByRole("heading", { name: "Hello world" })).toBeInTheDocument();
    expect(within(dialog).queryByText("Password")).not.toBeInTheDocument();
    expect(within(dialog).queryByText(/Hidden\. It is never shown\./)).not.toBeInTheDocument();
  });

  it("is not marked required on an edit, even when the stored column is not nullable", async () => {
    renderApp({ api: passwordServer(undefined, schemaWithPassword({ required: true })), entries: edit });
    await screen.findByText("Hidden. It is never shown.");
    const label = screen.getByText("Password", { selector: "label" });
    expect(label).not.toHaveTextContent("*");
  });
});

describe("a password on a new record", () => {
  const create = ["/staff/app/models/post?mode=create"];

  it("is a plain input from the start, marked required when the column needs one, with no Change button and no Cancel", async () => {
    renderApp({ api: passwordServer(undefined, schemaWithPassword({ required: true })), entries: create });
    const input = await screen.findByLabelText(/^Password/);
    expect(input).toHaveAttribute("type", "password");
    expect(input).toHaveAttribute("autocomplete", "new-password");
    expect(screen.getByText("Password", { selector: "label" })).toHaveTextContent("*");
    expect(screen.queryByRole("button", { name: "Change password" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Cancel changing password" })).not.toBeInTheDocument();
    expect(screen.queryByText("Hidden. It is never shown.")).not.toBeInTheDocument();
  });

  it("sends what was typed, and reports only the creation: a new account has no sign-ins to end", async () => {
    const api = passwordServer({ changed: true, sessions_revoked: 0, tokens_revoked: 0 });
    renderApp({ api, entries: create });
    await userEvent.type(await screen.findByLabelText(/^Title/), "Brand new");
    await userEvent.type(screen.getByLabelText(/^Password/), "correct horse battery");
    await userEvent.click(screen.getByRole("button", { name: "Create" }));

    expect(await screen.findByText("Created the post.")).toBeInTheDocument();
    expect(screen.queryByText(/Password changed/)).not.toBeInTheDocument();
    const [post] = api.requests.filter((r) => r.method === "POST" && new URL(r.url).pathname === "/staff/api/models/post");
    expect(await post!.json()).toEqual({ title: "Brand new", password: "correct horse battery" });
  });

  it("leaves an empty password out of the request, rather than sending a blank the server refuses", async () => {
    const api = passwordServer(undefined);
    renderApp({ api, entries: create });
    await userEvent.type(await screen.findByLabelText(/^Title/), "Brand new");
    await userEvent.click(screen.getByRole("button", { name: "Create" }));

    await screen.findByText("Created the post.");
    const [post] = api.requests.filter((r) => r.method === "POST" && new URL(r.url).pathname === "/staff/api/models/post");
    expect(await post!.json()).toEqual({ title: "Brand new" });
  });
});
