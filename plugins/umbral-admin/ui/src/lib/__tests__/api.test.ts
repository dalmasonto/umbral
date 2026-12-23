import { describe, expect, it, vi } from "vitest";
import { ApiError, createApiClient, filenameFromDisposition } from "../api";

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

describe("rate limiting (the login throttle)", () => {
  it("429 rate_limited carries how long to wait, from Retry-After", async () => {
    const { fetchImpl } = scripted(
      new Response(JSON.stringify({ error: { code: "rate_limited", message: "Too many attempts." } }), {
        status: 429,
        headers: { "Content-Type": "application/json", "Retry-After": "17" },
      }),
    );
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    api.setCsrf(CSRF);
    const e = (await api.post("/login", {}).catch((x: unknown) => x)) as ApiError;
    expect(e.status).toBe(429);
    expect(e.code).toBe("rate_limited");
    expect(e.retryAfter).toBe(17);
  });

  it("has no retryAfter when the header is absent or is not a number of seconds", async () => {
    const { fetchImpl } = scripted(
      json(500, { error: { code: "internal", message: "x" } }),
      new Response(JSON.stringify({ error: { code: "rate_limited", message: "x" } }), {
        status: 429,
        headers: { "Content-Type": "application/json", "Retry-After": "Wed, 21 Oct 2026 07:28:00 GMT" },
      }),
    );
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    expect(((await api.get("/a").catch((x: unknown) => x)) as ApiError).retryAfter).toBeUndefined();
    expect(((await api.get("/b").catch((x: unknown) => x)) as ApiError).retryAfter).toBeUndefined();
  });
});

describe("a rejected CSRF token is refreshed and the write retried once", () => {
  const stale = { token: "stale", header: "X-CSRF-Token" };
  const fresh = { token: "fresh", header: "X-CSRF-Token" };
  const plain403 = () => new Response("CSRF verification failed", { status: 403, headers: { "Content-Type": "text/plain" } });
  const envelope403 = () => json(403, { error: { code: "csrf_failed", message: "CSRF token missing or incorrect." } });

  it("recovers from a csrf_failed envelope (the API's own gate, and umbral-security for JSON requests)", async () => {
    const { fetchImpl, requests } = scripted(envelope403(), json(200, { saved: true }));
    const refreshCsrf = async () => fresh;
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl, refreshCsrf });
    api.setCsrf(stale);

    await expect(api.post("/models/post", { title: "Hi" })).resolves.toEqual({ saved: true });

    expect(requests).toHaveLength(2);
    expect(requests[0]!.headers.get("X-CSRF-Token")).toBe("stale");
    expect(requests[1]!.headers.get("X-CSRF-Token")).toBe("fresh");
    expect(await requests[1]!.json()).toEqual({ title: "Hi" }); // the body is sent again, unchanged
  });

  it("keeps the refreshed token for the writes that follow", async () => {
    const { fetchImpl, requests } = scripted(envelope403(), json(200, {}), json(200, {}));
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl, refreshCsrf: async () => fresh });
    api.setCsrf(stale);
    await api.post("/a", {});
    await api.post("/b", {});
    expect(requests[2]!.headers.get("X-CSRF-Token")).toBe("fresh");
  });

  it("gives up after one retry, so a server that keeps rejecting cannot loop", async () => {
    const { fetchImpl, requests } = scripted(envelope403(), envelope403());
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl, refreshCsrf: async () => fresh });
    api.setCsrf(stale);
    const e = (await api.post("/x", {}).catch((x: unknown) => x)) as ApiError;
    expect(e.code).toBe("csrf_failed");
    expect(requests).toHaveLength(2);
  });

  it("surfaces the failure when there is no way to refresh", async () => {
    const { fetchImpl, requests } = scripted(envelope403());
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl, refreshCsrf: async () => null });
    api.setCsrf(stale);
    const e = (await api.post("/x", {}).catch((x: unknown) => x)) as ApiError;
    expect(e.code).toBe("csrf_failed");
    expect(requests).toHaveLength(1);
  });

  it("does not refresh for an ordinary permission error", async () => {
    const { fetchImpl, requests } = scripted(json(403, { error: { code: "forbidden", message: "No." } }));
    let refreshed = false;
    const api = createApiClient({
      apiBase: "/admin/api",
      fetch: fetchImpl,
      refreshCsrf: async () => ((refreshed = true), fresh),
    });
    api.setCsrf(stale);
    const e = (await api.post("/x", {}).catch((x: unknown) => x)) as ApiError;
    expect(e.code).toBe("forbidden");
    expect(refreshed).toBe(false);
    expect(requests).toHaveLength(1);
  });

  describe("safety net: a 403 with no envelope (a CSRF rejection before umbral-security answers JSON)", () => {
    it("is retried once with a fresh token on a write, and succeeds if that was the problem", async () => {
      const { fetchImpl, requests } = scripted(plain403(), json(200, { ok: true }));
      const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl, refreshCsrf: async () => fresh });
      api.setCsrf(stale);
      await expect(api.post("/x", {})).resolves.toEqual({ ok: true });
      expect(requests.map((r) => r.headers.get("X-CSRF-Token"))).toEqual(["stale", "fresh"]);
    });

    it("is NOT renamed csrf_failed when the retry fails too: a proxy's 403 stays an accurate bad_response", async () => {
      const { fetchImpl, requests } = scripted(plain403(), plain403());
      const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl, refreshCsrf: async () => fresh });
      api.setCsrf(stale);
      const e = (await api.post("/x", {}).catch((x: unknown) => x)) as ApiError;
      expect(e.code).toBe("bad_response");
      expect(e.status).toBe(403);
      expect(requests).toHaveLength(2);
    });

    it("is never retried on a read", async () => {
      const { fetchImpl, requests } = scripted(plain403());
      const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl, refreshCsrf: async () => fresh });
      const e = (await api.get("/nav").catch((x: unknown) => x)) as ApiError;
      expect(e.code).toBe("bad_response");
      expect(requests).toHaveLength(1);
    });
  });

  it("surfaces the original error, and reports the refresh failure, when the token cannot be refreshed", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const { fetchImpl, requests } = scripted(envelope403());
    const refreshFailure = new Error("bootstrap is down");
    const api = createApiClient({
      apiBase: "/admin/api",
      fetch: fetchImpl,
      refreshCsrf: async () => {
        throw refreshFailure;
      },
    });
    api.setCsrf(stale);
    const e = (await api.post("/x", {}).catch((x: unknown) => x)) as ApiError;
    expect(e.code).toBe("csrf_failed"); // the write's own failure, not the refresh's
    expect(requests).toHaveLength(1);
    expect(warn).toHaveBeenCalledWith(expect.stringContaining("CSRF"), refreshFailure);
    warn.mockRestore();
  });
});

describe("a write that may answer with a file (an action's download)", () => {
  const csv = (disposition: string) =>
    new Response("id,title\n1,Hello\n", { status: 200, headers: { "Content-Type": "text/csv", "Content-Disposition": disposition } });

  it("returns the JSON result when the server answers JSON", async () => {
    const { fetchImpl } = scripted(json(200, { result: { kind: "refresh" }, matched: 3 }));
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    api.setCsrf(CSRF);
    const out = await api.postForResult<{ matched: number }>("/models/post/actions/archive", { ids: ["1"] });
    expect(out).toEqual({ kind: "json", data: { result: { kind: "refresh" }, matched: 3 } });
  });

  it("returns the file itself, with its name and type, when the server marks the response an attachment", async () => {
    const { fetchImpl } = scripted(csv('attachment; filename="export.csv"'));
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    api.setCsrf(CSRF);
    const out = await api.postForResult("/models/post/actions/export", { ids: ["1"] });
    expect(out.kind).toBe("file");
    if (out.kind !== "file") return;
    expect(out.file.filename).toBe("export.csv");
    expect(out.file.contentType).toBe("text/csv");
    expect(await out.file.blob.text()).toBe("id,title\n1,Hello\n");
  });

  it("prefers the UTF-8 filename when both are given", async () => {
    const { fetchImpl } = scripted(csv("attachment; filename=\"resume.csv\"; filename*=UTF-8''r%C3%A9sum%C3%A9.csv"));
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    api.setCsrf(CSRF);
    const out = await api.postForResult("/x", {});
    expect(out.kind === "file" && out.file.filename).toBe("résumé.csv");
  });

  it("does NOT treat a non-JSON 200 as a file unless it is an attachment (a proxy's HTML page is not a download)", async () => {
    const { fetchImpl } = scripted(new Response("<html>please log in</html>", { status: 200, headers: { "Content-Type": "text/html" } }));
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    api.setCsrf(CSRF);
    const e = (await api.postForResult("/x", {}).catch((x: unknown) => x)) as ApiError;
    expect(e.code).toBe("bad_response");
  });

  it("a plain write never accepts a file", async () => {
    const { fetchImpl } = scripted(csv('attachment; filename="export.csv"'));
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl });
    api.setCsrf(CSRF);
    const e = (await api.post("/x", {}).catch((x: unknown) => x)) as ApiError;
    expect(e.code).toBe("bad_response");
  });

  it("still reports failures as the envelope, and still refreshes a stale CSRF token once", async () => {
    const { fetchImpl, requests } = scripted(
      json(403, { error: { code: "csrf_failed", message: "CSRF token missing or incorrect." } }),
      json(422, { error: { code: "validation_failed", message: "Too many.", non_field: ["More than 10,000 rows match; narrow the filter."] } }),
    );
    const api = createApiClient({ apiBase: "/admin/api", fetch: fetchImpl, refreshCsrf: async () => ({ token: "fresh", header: "X-CSRF-Token" }) });
    api.setCsrf(CSRF);
    const e = (await api.postForResult("/x", {}).catch((x: unknown) => x)) as ApiError;
    expect(requests).toHaveLength(2);
    expect(e.code).toBe("validation_failed");
    expect(e.nonField).toEqual(["More than 10,000 rows match; narrow the filter."]);
  });
});

describe("filenameFromDisposition", () => {
  it("reads quoted, bare and UTF-8 forms, and says nothing when there is no name", () => {
    expect(filenameFromDisposition('attachment; filename="a b.csv"')).toBe("a b.csv");
    expect(filenameFromDisposition("attachment; filename=plain.csv")).toBe("plain.csv");
    expect(filenameFromDisposition("attachment; filename*=UTF-8''na%C3%AFve.txt")).toBe("naïve.txt");
    expect(filenameFromDisposition("attachment")).toBeNull();
    expect(filenameFromDisposition(null)).toBeNull();
  });

  it("never lets a name escape its directory", () => {
    expect(filenameFromDisposition('attachment; filename="../../etc/passwd"')).toBe("passwd");
    expect(filenameFromDisposition('attachment; filename="C:\\\\evil\\\\x.exe"')).toBe("x.exe");
  });
});
