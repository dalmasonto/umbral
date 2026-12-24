import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import type { MigrationCounts, PluginInfo, PluginsPayload } from "@/lib/api-types";
import { superuserBootstrap, envelope, json, renderApp, signedInServer } from "@/__tests__/harness";

const counts = (over: Partial<MigrationCounts> = {}): MigrationCounts => ({ applied: 0, pending: 0, out_of_order: 0, applied_but_missing: 0, ...over });
// The title is the key in title case unless the plugin states a spelling, which is what the server sends (`plugin_title`).
const plugin = (over: Partial<PluginInfo> = {}): PluginInfo => {
  const name = over.name ?? "auth";
  return {
    name,
    title: name.charAt(0).toUpperCase() + name.slice(1),
    order: 1,
    depends_on: [],
    models: [{ table: "auth_user", label: "Users" }],
    commands: [],
    migrations: { counts: counts({ applied: 2 }), entries: [{ name: "0001_initial", status: "applied" }, { name: "0002_user_flags", status: "applied" }] },
    ...over,
  };
};
const payload = (plugins: PluginInfo[], over: Partial<PluginsPayload> = {}): PluginsPayload => ({ plugins, views: [], migrations_available: true, ...over });

const superuser = superuserBootstrap();
const server = (body: PluginsPayload | Response) =>
  signedInServer({ "GET /staff/api/bootstrap": () => json(200, superuser), "GET /staff/api/system/plugins": () => (body instanceof Response ? body : json(200, body)) });
const open = ["/staff/app/system/plugins"];

const CLUB = plugin({
  name: "blog",
  title: "Blog",
  order: 2,
  depends_on: ["auth"],
  models: [{ table: "post", label: "Posts" }, { table: "comment", label: "Comments" }],
  commands: [{ name: "send-renewal-reminders", about: "Email members whose plan renews this week" }],
  migrations: {
    counts: counts({ applied: 14, pending: 2 }),
    entries: [
      { name: "0013_comment_flag", status: "applied" },
      { name: "0014_post_auto_renew", status: "applied" },
      { name: "0015_post_refund_reason", status: "pending" },
      { name: "0016_post_promo_code", status: "pending" },
    ],
  },
});

beforeEach(() => window.localStorage.clear());

describe("the plugins screen", () => {
  it("lists every plugin in load order with its models and migrations, flagging what is pending", async () => {
    renderApp({ api: server(payload([plugin(), CLUB])), entries: open });
    const table = await screen.findByRole("table", { name: "Plugins in load order" });

    const auth = within(table).getByRole("row", { name: "Auth" });
    expect(within(auth).getAllByRole("cell")[0]).toHaveTextContent("1");
    expect(within(auth).getByText("2 applied")).toBeInTheDocument();

    // "blog" is labelled as the sidebar labels it ("Blog"), not as the raw plugin name.
    const blog = within(table).getByRole("row", { name: "Blog" });
    expect(within(blog).getByText("14 applied")).toBeInTheDocument();
    expect(within(blog).getByText("2 pending")).toBeInTheDocument();
  });

  it("arrives with a plugin already open: the first, or the one the address names, never an empty box with an instruction", async () => {
    const first = renderApp({ api: server(payload([plugin(), CLUB])), entries: open });
    // No plugin in the address: the first in load order is shown, and its row says so.
    expect(await screen.findByRole("heading", { name: "Auth" })).toBeInTheDocument();
    expect(await screen.findByRole("row", { name: "Auth" })).toHaveAttribute("aria-current", "true");
    expect(screen.getByRole("row", { name: "Blog" })).not.toHaveAttribute("aria-current");
    expect(screen.queryByText(/Choose a plugin/)).not.toBeInTheDocument();
    first.unmount();

    renderApp({ api: server(payload([plugin(), CLUB])), entries: ["/staff/app/system/plugins?plugin=blog"] });
    expect(await screen.findByRole("heading", { name: "Blog" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Auth" })).not.toBeInTheDocument();
  });

  it("a plugin the address names that does not exist falls back to the first, not to nothing", async () => {
    renderApp({ api: server(payload([plugin(), CLUB])), entries: ["/staff/app/system/plugins?plugin=nonesuch"] });
    expect(await screen.findByRole("heading", { name: "Auth" })).toBeInTheDocument();
  });

  it("a plugin with no migrations shows a dash, not '0 applied'", async () => {
    const bare = plugin({ name: "sessions", order: 3, models: [], migrations: { counts: counts(), entries: [] } });
    renderApp({ api: server(payload([plugin(), bare])), entries: open });
    const table = await screen.findByRole("table", { name: "Plugins in load order" });
    const row = within(table).getByRole("row", { name: "Sessions" });
    expect(within(row).getByLabelText("No migrations")).toHaveTextContent("—");
    expect(within(row).queryByText(/applied/)).not.toBeInTheDocument();
    // A plugin that has migrations is still counted.
    expect(within(within(table).getByRole("row", { name: "Auth" })).getByText("2 applied")).toBeInTheDocument();
  });

  it("a plugin opens its models as links, its newest migrations with their status, and its commands", async () => {
    renderApp({ api: server(payload([plugin(), CLUB])), entries: open });
    await userEvent.click(await screen.findByRole("row", { name: "Blog" }));

    expect(await screen.findByRole("heading", { name: "Blog" })).toBeInTheDocument();
    expect(screen.getByText(/Loaded 2nd/)).toBeInTheDocument();
    const models = screen.getByRole("heading", { name: /^Models/ }).closest("section")!;
    expect(within(models).getByRole("link", { name: "Posts" })).toHaveAttribute("href", "/staff/app/models/post");
    expect(within(models).getByRole("link", { name: "Comments" })).toHaveAttribute("href", "/staff/app/models/comment");

    // Newest first, three of them, the older one counted rather than listed.
    const names = screen.getAllByText(/^00\d\d_/).map((el) => el.textContent);
    expect(names).toEqual(["0016_post_promo_code", "0015_post_refund_reason", "0014_post_auto_renew"]);
    expect(screen.getAllByText("Pending")).toHaveLength(2);
    expect(screen.getByText("1 earlier migration is listed in the total above.")).toBeInTheDocument();

    expect(screen.getByText("send-renewal-reminders")).toBeInTheDocument();
    expect(screen.getByText("Email members whose plan renews this week")).toBeInTheDocument();
  });

  it("a model whose reference leads to the audit log links there, whatever its table is called", async () => {
    const trail = plugin({
      name: "trail",
      order: 3,
      models: [{ table: "event_trail", label: "Audit log", target: "audit" }, { table: "note", label: "Notes", target: "model" }, { table: "tag", label: "Tags" }],
    });
    renderApp({ api: server(payload([plugin(), trail])), entries: open });
    await userEvent.click(await screen.findByRole("row", { name: "Trail" }));

    const models = (await screen.findByRole("heading", { name: /^Models/ })).closest("section")!;
    expect(within(models).getByRole("link", { name: "Audit log" })).toHaveAttribute("href", "/staff/app/system/audit");
    expect(within(models).getByRole("link", { name: "Notes" })).toHaveAttribute("href", "/staff/app/models/note");
    // A reference that says nothing about where it leads is a model.
    expect(within(models).getByRole("link", { name: "Tags" })).toHaveAttribute("href", "/staff/app/models/tag");
  });

  it("a model that is listed but has no screen is plain text with a caption, never a link, never a disabled one", async () => {
    const admin = plugin({
      name: "admin",
      order: 3,
      models: [{ table: "event_log", label: "Admin history", target: "none", target_note: "Read through each record's History." }, { table: "note", label: "Notes", target: "model" }],
    });
    renderApp({ api: server(payload([plugin(), admin])), entries: open });
    await userEvent.click(await screen.findByRole("row", { name: "Admin" }));

    const models = (await screen.findByRole("heading", { name: /^Models/ })).closest("section")!;
    const name = within(models).getByText("Admin history");
    expect(name.tagName).toBe("SPAN");
    expect(within(models).queryByRole("link", { name: "Admin history" })).not.toBeInTheDocument();
    expect(name).not.toHaveAttribute("aria-disabled");
    // Same ink as its neighbour: it is drawn as real, not muted as if unavailable.
    expect(name.className).not.toMatch(/muted/);
    expect(within(models).getByText("Read through each record's History.")).toBeInTheDocument();
    expect(within(models).getAllByRole("link")).toHaveLength(1);
  });

  it("each model with no screen says its own sentence, as the server sent it, and one sent without a sentence gets no caption (never a guessed one)", async () => {
    const admin = plugin({
      name: "admin",
      order: 3,
      models: [
        { table: "event_log", label: "Admin history", target: "none", target_note: "Read through each record's History." },
        { table: "user_pref", label: "User preferences", target: "none", target_note: "Each person's own settings, saved as they use the admin." },
        { table: "orphan_trail", label: "Orphan trail", target: "none" },
      ],
    });
    renderApp({ api: server(payload([plugin(), admin])), entries: open });
    await userEvent.click(await screen.findByRole("row", { name: "Admin" }));

    const models = (await screen.findByRole("heading", { name: /^Models/ })).closest("section")!;
    const item = (label: string) => within(models).getByText(label).closest("li")!;
    expect(within(item("Admin history")).getByText("Read through each record's History.")).toBeInTheDocument();
    expect(within(item("Admin history")).queryByText(/Each person's own settings/)).not.toBeInTheDocument();
    expect(within(item("User preferences")).getByText("Each person's own settings, saved as they use the admin.")).toBeInTheDocument();
    expect(within(item("User preferences")).queryByText(/Read through each record/)).not.toBeInTheDocument();
    // No sentence from the server: the name alone, and nothing borrowed from a neighbour.
    expect(item("Orphan trail").textContent).toBe("Orphan trail");
  });

  it("the plugins it depends on are buttons that go to them, and the choice is in the URL", async () => {
    const { router } = renderApp({ api: server(payload([plugin(), CLUB])), entries: ["/staff/app/system/plugins?plugin=blog"] });
    await userEvent.click(await screen.findByRole("button", { name: "Auth" }));
    expect(router.state.location.search).toBe("?plugin=auth");
    expect(await screen.findByRole("heading", { name: "Auth" })).toBeInTheDocument();
  });

  describe("a plugin is named by its own title", () => {
    // `rest` owns no model, so the sidebar has no label for it; a title derived from the key would spell it "Rest" and "Oauth".
    const REST = plugin({ name: "rest", title: "REST", order: 3, depends_on: ["oauth"], models: [] });
    const OAUTH = plugin({ name: "oauth", title: "OAuth", order: 2, models: [] });
    const RLS = plugin({ name: "umbral-rls", title: "Row-level security", order: 4, models: [] });

    it("in the list, as the heading of its detail, and on the button of the plugin it depends on: the title, never the key in title case", async () => {
      renderApp({ api: server(payload([plugin(), OAUTH, REST, RLS])), entries: ["/staff/app/system/plugins?plugin=rest"] });
      expect(await screen.findByRole("row", { name: "REST" })).toBeInTheDocument();
      expect(screen.getByRole("row", { name: "OAuth" })).toBeInTheDocument();
      expect(screen.getByRole("row", { name: "Row-level security" })).toBeInTheDocument();
      expect(screen.getByRole("heading", { name: "REST" })).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "OAuth" })).toBeInTheDocument();
      // The derived spellings are nowhere on the screen.
      for (const wrong of ["Rest", "Oauth", "Umbral rls", "Umbral-rls"]) expect(screen.queryByText(wrong)).not.toBeInTheDocument();
    });

    it("the filter finds it by its title, not only by its key", async () => {
      renderApp({ api: server(payload([plugin(), OAUTH, REST, RLS])), entries: open });
      await screen.findByRole("table", { name: "Plugins in load order" });
      await userEvent.type(screen.getByRole("textbox", { name: "Filter plugins" }), "row-level");
      expect(screen.getByRole("row", { name: "Row-level security" })).toBeInTheDocument();
      expect(screen.queryByRole("row", { name: "Auth" })).not.toBeInTheDocument();
    });

    it("a dependency the registry does not list is shown as the key it was given, not as an invented title", async () => {
      renderApp({ api: server(payload([plugin({ name: "tenants", title: "Tenants", order: 2, depends_on: ["ghost_plugin"], models: [] })])), entries: ["/staff/app/system/plugins?plugin=tenants"] });
      expect(await screen.findByRole("button", { name: "ghost_plugin" })).toBeInTheDocument();
      expect(screen.queryByText("Ghost plugin")).not.toBeInTheDocument();
    });
  });

  it("when the migration report cannot be built it says unavailable, never a zero", async () => {
    renderApp({ api: server(payload([plugin({ migrations: null })], { migrations_available: false })), entries: ["/staff/app/system/plugins?plugin=auth"] });
    expect(await screen.findByText("Unavailable")).toBeInTheDocument();
    expect(screen.getByText("The migration status could not be read.")).toBeInTheDocument();
    expect(screen.queryByText(/0 applied/)).not.toBeInTheDocument();
    expect(screen.getByText("Migration status could not be read, so it is not shown.")).toBeInTheDocument();
  });

  it("drift is visible: out-of-order and missing-file migrations are named, not folded into 'applied'", async () => {
    const drifted = plugin({ migrations: { counts: counts({ applied: 3, out_of_order: 1, applied_but_missing: 1 }), entries: [{ name: "0002_x", status: "out_of_order" }, { name: "0003_y", status: "applied_but_missing" }] } });
    renderApp({ api: server(payload([drifted])), entries: ["/staff/app/system/plugins?plugin=auth"] });
    expect(await screen.findByText("1 out of order")).toBeInTheDocument();
    expect(screen.getByText("1 applied, file missing")).toBeInTheDocument();
    expect(screen.getAllByText("Out of order").length).toBeGreaterThan(0);
  });

  it("filters the list by name, and says when nothing matches", async () => {
    renderApp({ api: server(payload([plugin(), CLUB])), entries: open });
    await screen.findByRole("table", { name: "Plugins in load order" });
    await userEvent.type(screen.getByRole("textbox", { name: "Filter plugins" }), "blo");
    expect(screen.queryByRole("row", { name: "Auth" })).not.toBeInTheDocument();
    expect(screen.getByRole("row", { name: "Blog" })).toBeInTheDocument();
    await userEvent.clear(screen.getByRole("textbox", { name: "Filter plugins" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Filter plugins" }), "zzz");
    expect(screen.getByText("No plugin matches.")).toBeInTheDocument();
  });

  it("anyone but a superuser is told they do not have access, rather than shown an empty list", async () => {
    renderApp({ api: server(envelope(403, "forbidden", "Only superusers may see this.")), entries: open });
    expect(await screen.findByText("You don't have access to this")).toBeInTheDocument();
    expect(screen.getByText("Only superusers may see this.")).toBeInTheDocument();
  });
});
