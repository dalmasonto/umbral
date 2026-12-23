import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  bootstrapPayload,
  envelope,
  json,
  mockApi,
  postServer,
  recordDoc,
  renderApp,
  signedInServer,
  superuserBootstrap,
  unauthenticated,
} from "@/__tests__/harness";
import type { Branding } from "@/lib/api-types";

// What the browser tab, the history and a bookmark call each kind of page. The site is "Shop" throughout, so a title that forgot the
// site, or took the product's name instead, is a different string.
const SHOP: Branding = { site_title: "Shop", site_description: "", brand_color: "", version_label: null };
const shop = () => bootstrapPayload({ branding: SHOP });

const tab = (expected: string) => waitFor(() => expect(document.title).toBe(expected));

beforeEach(() => {
  window.localStorage.clear();
  document.title = "Admin"; // what index.html says before the app has named anything
});
afterEach(() => {
  document.title = "Admin";
});

describe("the tab names the page", () => {
  it("the Dashboard is 'Dashboard · Shop'", async () => {
    renderApp({ api: signedInServer({ "GET /staff/api/bootstrap": () => json(200, shop()) }) });
    await tab("Dashboard · Shop");
  });

  it("a model's list is the model, then the site: its plugin is a heading in the sidebar, not part of the name", async () => {
    const api = postServer();
    api.handlers["GET /staff/api/bootstrap"] = () => json(200, shop());
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await tab("Posts · Shop");
  });

  it("a record is its label, then its model, then the site; until it has loaded it is '#1'", async () => {
    const api = postServer();
    api.handlers["GET /staff/api/bootstrap"] = () => json(200, shop());
    let release: () => void = () => undefined;
    const loaded = new Promise<void>((resolve) => (release = resolve));
    api.handlers["GET /staff/api/models/post/1"] = async () => {
      await loaded;
      return json(200, recordDoc());
    };
    renderApp({ api, entries: ["/staff/app/models/post/1"] });

    await tab("#1 · Posts · Shop");
    release();
    await tab("Hello world · Posts · Shop");
  });

  it("a record that does not exist keeps '#1': there is no label to give it", async () => {
    const api = postServer();
    api.handlers["GET /staff/api/bootstrap"] = () => json(200, shop());
    api.handlers["GET /staff/api/models/post/1"] = () => envelope(404, "not_found", "No post with id 1.");
    renderApp({ api, entries: ["/staff/app/models/post/1"] });
    await screen.findByText(/doesn't exist/);
    expect(document.title).toBe("#1 · Posts · Shop");
  });

  it("a System screen is its own name: 'System' is a heading, not a page", async () => {
    renderApp({ api: signedInServer({ "GET /staff/api/bootstrap": () => json(200, superuserBootstrap({ branding: SHOP })) }), entries: ["/staff/app/system/audit"] });
    await tab("Audit log · Shop");
  });

  it("an app's own page is its name, without the group of the sidebar it sits under", async () => {
    renderApp({ api: signedInServer({ "GET /staff/api/bootstrap": () => json(200, shop()) }), entries: ["/staff/app/views/reports/sales"] });
    await tab("Sales report · Shop");
  });

  it("the sign-in screen is 'Sign in': the site's title is not known before someone has signed in", async () => {
    renderApp({ api: mockApi({ "GET /staff/api/bootstrap": () => unauthenticated() }), entries: ["/staff/app/login"] });
    await screen.findByRole("heading", { name: "Sign in" });
    expect(document.title).toBe("Sign in");
  });

  it("a site with no title of its own is the product's name, the same word as the sidebar", async () => {
    renderApp({ api: signedInServer({ "GET /staff/api/bootstrap": () => json(200, bootstrapPayload({ branding: { ...SHOP, site_title: "" } })) }) });
    await tab("Dashboard · umbral admin");
    expect(within(await screen.findByRole("link", { name: "Home" })).getByText("umbral admin")).toBeInTheDocument();
  });
});

describe("the tab follows the person around", () => {
  it("changes when they open another page, and when the record they opened is a different one", async () => {
    const api = postServer();
    api.handlers["GET /staff/api/bootstrap"] = () => json(200, shop());
    api.handlers["GET /staff/api/models/post/1"] = () => json(200, recordDoc());
    api.handlers["GET /staff/api/models/post/2"] = () => json(200, recordDoc({ label: "Second post", link: { id: 2, table: "post", label: "Second post" } }));
    const { router } = renderApp({ api });
    await tab("Dashboard · Shop");

    await userEvent.click(await screen.findByRole("link", { name: "Posts" }));
    await tab("Posts · Shop");

    await router.navigate("/models/post/1");
    await tab("Hello world · Posts · Shop");
    await router.navigate("/models/post/2");
    await tab("Second post · Posts · Shop");

    await router.navigate("/");
    await tab("Dashboard · Shop");
  });
});

describe("an address that holds nothing", () => {
  it("a path no route has is 'Not found · Shop'", async () => {
    renderApp({ api: signedInServer({ "GET /staff/api/bootstrap": () => json(200, shop()) }), entries: ["/staff/app/nowhere/at/all"] });
    await tab("Not found · Shop");
  });

  it("a model that does not exist is 'Not found · Shop', not the name in the URL", async () => {
    const api = signedInServer({
      "GET /staff/api/bootstrap": () => json(200, shop()),
      "GET /staff/api/models/nope/schema": () => envelope(404, "not_found", "No model with table `nope`."),
    });
    renderApp({ api, entries: ["/staff/app/models/nope"] });
    await tab("Not found · Shop");
  });

  it("a record of a model that does not exist is 'Not found · Shop' too, not '#7 · nope · Shop'", async () => {
    const api = signedInServer({
      "GET /staff/api/bootstrap": () => json(200, shop()),
      "GET /staff/api/models/nope/schema": () => envelope(404, "not_found", "No model with table `nope`."),
    });
    renderApp({ api, entries: ["/staff/app/models/nope/7"] });
    await tab("Not found · Shop");
  });

  it("a view that does not exist is 'Not found · Shop'", async () => {
    const api = signedInServer({
      "GET /staff/api/bootstrap": () => json(200, shop()),
      "GET /staff/api/views/no/such/view": () => envelope(404, "not_found", "There is no view `no/such/view`."),
    });
    renderApp({ api, entries: ["/staff/app/views/no/such/view"] });
    await tab("Not found · Shop");
  });

  it("a model the viewer may not open is still named: 'Not found' would be a different claim from 'no access'", async () => {
    const api = postServer();
    api.handlers["GET /staff/api/bootstrap"] = () => json(200, shop());
    api.handlers["GET /staff/api/models/post/schema"] = () => envelope(403, "forbidden", "You do not have permission to view this model.");
    renderApp({ api, entries: ["/staff/app/models/post"] });
    expect(await screen.findByText("You don't have access to this")).toBeInTheDocument();
    expect(document.title).toBe("Posts · Shop");
  });
});
