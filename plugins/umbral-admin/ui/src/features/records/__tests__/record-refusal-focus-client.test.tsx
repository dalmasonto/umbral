/**
 * W3, the other kind of refusal: the form's own. Today no control can hand the form a value its codec refuses (a number input and a time input
 * will not hold text that is not a number or a time), so the codec is made to refuse one value here, which is what the form does the day a
 * kind that can be mistyped is added. The refusal must reach the same place as the server's: the field, and nothing sent.
 */
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { json, modelSchema, postServer, recordDoc, renderApp } from "@/__tests__/harness";

vi.mock("@/features/records/field-codecs", async (original) => {
  const real = await original<typeof import("@/features/records/field-codecs")>();
  return {
    ...real,
    toApiValue: (field: Parameters<typeof real.toApiValue>[0], value: Parameters<typeof real.toApiValue>[1]) =>
      field.name === "views" && value === "12005" ? ({ ok: false, message: "Enter a number." } as const) : real.toApiValue(field, value),
  };
});

beforeEach(() => window.localStorage.clear());

describe("when the form itself refuses a value", () => {
  it("focus goes to the field, the message is under it, and nothing is sent", async () => {
    const api = postServer(undefined, modelSchema({ label_singular: "Post" }));
    api.handlers["GET /staff/api/models/post/1"] = () => json(200, recordDoc());
    api.handlers["PATCH /staff/api/models/post/1"] = () => json(200, recordDoc());
    renderApp({ api, entries: ["/staff/app/models/post?record=1&mode=edit"] });
    await userEvent.type(await screen.findByLabelText(/^Views/), "5");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("Enter a number.");
    await waitFor(() => expect(screen.getByLabelText(/^Views/)).toHaveFocus());
    expect(api.requests.filter((request) => request.method === "PATCH")).toHaveLength(0);
  });
});
