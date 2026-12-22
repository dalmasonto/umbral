import { describe, expect, it } from "vitest";
import { ApiError, createApiClient } from "../api";

/** A scripted `fetch`: records every request and answers with the next canned response. */
function scripted(...replies: Array<Response | Error>) {
  const requests: Request[] = [];
  const fetchImpl: typeof fetch = async (input, init) => {
    requests.push(new Request(new URL(String(input), "http://admin.test"), init));
    const reply = replies.shift();
    if (!reply) throw new Error("unexpected extra request");
    if (reply instanceof Error) throw reply;
    return reply;
  };
  return { fetchImpl, requests };
}

const json = (status: number, body: unknown) =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });

const CSRF = { token: "tok-123", header: "X-CSRF-Token" };

describe("reads", () => {
  it("GETs apiBase + path with the query encoded, skipping undefined, and parses JSON", async () => {
    const { fetchImpl, requests } = scripted(json(200, { ok: true }));
    const api = createApiClient({ apiBase: "/staff/api", fetch: fetchImpl });

    const out = await api.get<{ ok: boolean }>("/nav", { counts: 1, q: "a b&c", skip: undefined, flag: false });

    expect(out).toEqual({ ok: true });
    const req = requests[0]!;
    expect(req.method).toBe("GET");
    expect(new URL(req.url).pathname).toBe("/staff/api/nav");
    expect(new URL(req.url).searchParams.get("q")).toBe("a b&c");
    expect(new URL(req.url).searchParams.get("counts")).toBe("1");
    expect(new URL(req.url).searchParams.get("flag")).toBe("false");
    expect(new URL(req.url).searchParams.has("skip")).toBe(false);
    expect(req.headers.get("Accept")).toBe("application/json");
    expect(req.credentials).toBe("same-origin");
  });

  it("sends no CSRF header on reads, even once a token is set", async () => {
    const { fetchImpl, requests } = scripted(json(200, {}));
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    api.setCsrf(CSRF);
    await api.get("/nav");
    expect(requests[0]!.headers.has("X-CSRF-Token")).toBe(false);
  });
});

describe("writes", () => {
  it.each([
    ["post", "POST"],
    ["put", "PUT"],
    ["patch", "PATCH"],
    ["delete", "DELETE"],
  ] as const)("%s sends the CSRF header named by the server and a JSON body", async (method, verb) => {
    const { fetchImpl, requests } = scripted(json(200, { id: 7 }));
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    api.setCsrf({ token: "tok-123", header: "X-Custom-CSRF" });

    const out = await api[method]<{ id: number }>("/models/post/7", { title: "Hi" });

    expect(out).toEqual({ id: 7 });
    const req = requests[0]!;
    expect(req.method).toBe(verb);
    expect(req.headers.get("X-Custom-CSRF")).toBe("tok-123");
    expect(req.headers.get("Content-Type")).toBe("application/json");
    expect(await req.json()).toEqual({ title: "Hi" });
  });

  it("refuses to write before a CSRF token is known, without touching the network", async () => {
    const { fetchImpl, requests } = scripted();
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    await expect(api.post("/x", {})).rejects.toThrow(/csrf/i);
    expect(requests).toHaveLength(0);
  });

  it("resolves undefined for 204 No Content", async () => {
    const { fetchImpl } = scripted(new Response(null, { status: 204 }));
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    api.setCsrf(CSRF);
    await expect(api.delete("/models/post/7")).resolves.toBeUndefined();
  });
});

describe("errors use the server's envelope", () => {
  it("422 validation_failed carries per-field and non-field messages", async () => {
    const { fetchImpl } = scripted(
      json(422, {
        error: {
          code: "validation_failed",
          message: "Please fix the errors below.",
          fields: { title: ["This field is required."] },
          non_field: ["Pick either a slug or a title."],
        },
      }),
    );
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    api.setCsrf(CSRF);

    const error = await api.patch("/models/post/7", {}).catch((e: unknown) => e);

    expect(error).toBeInstanceOf(ApiError);
    const e = error as ApiError;
    expect(e.status).toBe(422);
    expect(e.code).toBe("validation_failed");
    expect(e.message).toBe("Please fix the errors below.");
    expect(e.fields).toEqual({ title: ["This field is required."] });
    expect(e.nonField).toEqual(["Pick either a slug or a title."]);
  });

  it("401 unauthenticated carries the login URL", async () => {
    const { fetchImpl } = scripted(
      json(401, { error: { code: "unauthenticated", message: "Sign in.", login_url: "/staff/login" } }),
    );
    const api = createApiClient({ apiBase: "/staff/api", fetch: fetchImpl });
    const e = (await api.get("/bootstrap").catch((x: unknown) => x)) as ApiError;
    expect(e.code).toBe("unauthenticated");
    expect(e.loginUrl).toBe("/staff/login");
    expect(e.isUnauthenticated).toBe(true);
  });

  it("403 csrf_failed is distinguishable from a permission error", async () => {
    const { fetchImpl } = scripted(
      json(403, { error: { code: "csrf_failed", message: "CSRF token missing or incorrect." } }),
    );
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    api.setCsrf(CSRF);
    const e = (await api.post("/x", {}).catch((x: unknown) => x)) as ApiError;
    expect(e.status).toBe(403);
    expect(e.code).toBe("csrf_failed");
  });

  it("a failure that is not the envelope (a proxy's HTML 502) is still an ApiError, never swallowed", async () => {
    const { fetchImpl } = scripted(new Response("<h1>Bad Gateway</h1>", { status: 502 }));
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    const e = (await api.get("/nav").catch((x: unknown) => x)) as ApiError;
    expect(e).toBeInstanceOf(ApiError);
    expect(e.status).toBe(502);
    expect(e.code).toBe("bad_response");
    expect(e.message).toMatch(/502/);
  });

  it("a successful response that is not JSON is an error too", async () => {
    const { fetchImpl } = scripted(new Response("<html>login page</html>", { status: 200 }));
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    const e = (await api.get("/nav").catch((x: unknown) => x)) as ApiError;
    expect(e).toBeInstanceOf(ApiError);
    expect(e.code).toBe("bad_response");
  });

  it("a network failure becomes an ApiError with status 0 and keeps its cause", async () => {
    const cause = new TypeError("Failed to fetch");
    const { fetchImpl } = scripted(cause);
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    const e = (await api.get("/nav").catch((x: unknown) => x)) as ApiError;
    expect(e).toBeInstanceOf(ApiError);
    expect(e.status).toBe(0);
    expect(e.code).toBe("network_error");
    expect(e.cause).toBe(cause);
  });
});
