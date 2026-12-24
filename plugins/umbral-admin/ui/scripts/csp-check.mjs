#!/usr/bin/env node
/**
 * Measures the admin SPA under the production Content-Security-Policy, in a real browser.
 *
 * It builds the UI into a scratch directory (never `dist/`), serves it with a mock API answered from the contract fixtures and the
 * policy `SecurityPlugin::production_hardened()` sends (`default-src 'self'; ...`, so no inline <style> and no inline style
 * attributes), drives a private headless Chrome through the main screens over the DevTools protocol, and prints every
 * `securitypolicyviolation` it sees. It exits non-zero if there is one.
 *
 *   npm run check:csp            Chrome is found as google-chrome / chromium, or set CHROME=/path/to/chrome
 *   SHOTS=/tmp/shots npm run check:csp   also writes a screenshot of each screen there
 *
 * The unit suite (src/__tests__/csp.test.tsx) pins the three known causes; this is the measurement that finds the next one.
 *
 * A screen may also carry layout `checks`: expressions run in the page that each return a list of problems (empty is fine). jsdom has
 * no layout, so a pinned column that clips its buttons can only be seen here. The same exit code covers both.
 */
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateSync } from "node:zlib";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const CONTRACTS = join(ROOT, "src", "__contracts__");
const BASE = "/admin";
const CSP = "default-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'";

/** What the mock server answers for the current screen: whether the account's sidebar is collapsed (D8 measures the dashboard both ways). */
const mock = { collapsed: false, /** Posts the screen has deleted: the list stops showing them, as a server that forgot them would. */ deleted: new Set() };
const fixture = (name) => JSON.parse(readFileSync(join(CONTRACTS, `${name}.json`), "utf8")).body;

/** A solid, opaque PNG of the given size and colour: a real file for the file input to be given, with a width and height a test can name. */
function solidPng(width, height, [r, g, b]) {
  const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (bytes) => {
    let c = 0xffffffff;
    for (const byte of bytes) c = crcTable[(c ^ byte) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length);
    const sum = Buffer.alloc(4);
    sum.writeUInt32BE(crc(body));
    return Buffer.concat([length, body, sum]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([8, 2, 0, 0, 0], 8); // 8 bits, RGB, no interlace
  const row = Buffer.concat([Buffer.from([0]), Buffer.from(Array.from({ length: width }, () => [r, g, b]).flat())]); // filter 0, then the pixels
  const pixels = Buffer.concat(Array.from({ length: height }, () => row));
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", header), chunk("IDAT", deflateSync(pixels)), chunk("IEND", Buffer.alloc(0))]);
}
const PICK_WIDTH = 24;
const PICK_HEIGHT = 16;
const entry = (key, title, kind, cols = 6) => ({ key, title, kind, default_span: { cols, rows: 1 }, span: { cols, rows: 1 }, filters: [] });
const CATALOG = [
  entry("card", "Revenue", "card", 4),
  entry("line", "Signups", "line"),
  entry("bar", "Orders", "bar"),
  entry("donut", "Status", "donut", 4),
  entry("radial", "Goal", "radial", 4),
  entry("heat", "Traffic", "heatmap", 4),
  entry("table", "Recent", "table", 12),
  // A narrow table (4 of 12 columns, about the 304px card Designer measured): a long title, a short status and a number. D7: a column that
  // could not shrink made the table wider than this card.
  entry("posts", "Recent posts", "table", 4),
  // Half width, shaped like Designer's "Recent orders": a long order and a Total (87px of the Total column was hidden at 1024px).
  entry("orders", "Recent orders", "table", 6),
  // Two text columns and a date, at half width: the lab case where equal shares cut two of three emails with half the User column empty.
  entry("signups", "Recent signups", "table", 6),
  // The "At a glance" variants: a card whose title is its link, two cards that could not be read or counted, a line as an area, a bar
  // running sideways, a gauge with a status line, and a feed with one change nobody made.
  entry("linked", "Users", "card", 3),
  entry("unread", "Staff", "card", 3),
  entry("uncount", "Signed in now", "card", 3),
  entry("area", "Signups area", "line"),
  entry("hbar", "Models by plugin", "bar", 3),
  entry("gauge", "Migrations", "radial", 3),
  entry("feed", "Recent changes", "feed", 6),
];
const DAYS = Array.from({ length: 14 }, (_, i) => `2026-12-${String(i + 1).padStart(2, "0")}`);
const PAYLOADS = {
  card: { kind: "card", value: "811.22", unit: "USD", icon: "users", subtitle: "Last 30 days", delta_percent: 4.2, delta_label: "vs previous", sparkline: [1, 3, 2, 5, 4, 6] },
  line: { kind: "line", x_type: "date", series: [{ name: "Signups", points: DAYS.map((x, i) => ({ x, y: ((i * 3) % 7) + 2 })) }, { name: "Churn", points: DAYS.map((x, i) => ({ x, y: (i % 4) + 1 })) }] },
  bar: { kind: "bar", x_type: "date", series: [{ name: "Orders", points: DAYS.map((x, i) => ({ x, y: ((i * 5) % 9) + 3 })) }] },
  donut: { kind: "donut", slices: [{ label: "Paid", value: 60 }, { label: "Open", value: 30 }, { label: "Void", value: 10 }] },
  radial: { kind: "radial", tracks: [{ label: "Goal", value: 73 }] },
  heat: { kind: "heatmap", rows: [{ name: "Mon", cells: [{ x: "00", y: 1 }, { x: "06", y: 5 }, { x: "12", y: 3 }] }, { name: "Tue", cells: [{ x: "00", y: 2 }, { x: "06", y: 4 }, { x: "12", y: 6 }] }] },
  // Two long values: an order number that breaks at its hyphen, and a title that is longer than the tile (both wrapped, and made their row taller than the rest).
  table: { kind: "table", columns: [{ key: "a", label: "Name", kind: "text" }, { key: "b", label: "Total", kind: "number" }], rows: [{ a: "Alpha", b: 12 }, { a: "CANCEL-005", b: 7 }, { a: "A post title long enough that it would wrap onto a second line in a narrow tile and make its row taller than the rest of them, then keep going well past the end of any card this dashboard can draw so that it has to be cut", b: 3 }, { a: "Beta", b: 7 }], view_all_url: null },
  posts: { kind: "table", columns: [{ key: "title", label: "Title", kind: "text" }, { key: "status", label: "Status", kind: "status" }, { key: "views", label: "Views", kind: "number" }], rows: [{ title: "A post title long enough that it would wrap onto a second line in a narrow tile and make its row taller than the rest of them, then keep going well past the end of any card this dashboard can draw so that it has to be cut", status: "Published", views: 1204 }, { title: "Launch day", status: "Draft", views: 12 }, { title: "CANCEL-005", status: "Scheduled", views: 87 }, { title: "Hello", status: "Published", views: 3 }], view_all_url: null },
  orders: { kind: "table", columns: [{ key: "order", label: "Order", kind: "text" }, { key: "total", label: "Total", kind: "money" }], rows: [{ order: "A post title long enough that it would wrap onto a second line in a narrow tile and make its row taller than the rest of them, then keep going well past the end of any card this dashboard can draw so that it has to be cut", total: 326.84 }, { order: "CANCEL-005", total: 12 }, { order: "INV-2026-0412", total: 1204.5 }, { order: "Hello", total: 3 }], view_all_url: null },
  // Designer's "Recent signups": two text columns (a short username, a longer email) and a date. The username stays whole and the email gives way.
  signups: { kind: "table", columns: [{ key: "user", label: "User", kind: "text" }, { key: "email", label: "Email", kind: "text" }, { key: "joined", label: "Joined", kind: "date" }], rows: [{ user: "wanjiru", email: "wanjiru@club.example", joined: "Dec 20, 2026" }, { user: "otieno", email: "otieno@lakeside.example", joined: "Dec 20, 2026" }, { user: "brian.k", email: "brian@riftvalley.example", joined: "Dec 19, 2026" }], view_all_url: null },
  linked: { kind: "card", value: "1,204", subtitle: "Last 30 days", delta_percent: 8.4, delta_label: "vs previous 30 days", sparkline: [1, 3, 2, 5, 4, 6], href: "/admin/app/models/cpost" },
  unread: { kind: "card", value: "—", state: "unreadable" },
  uncount: { kind: "card", value: "—", state: "uncountable" },
  area: { kind: "line", x_type: "date", area: true, series: [{ name: "Signups", points: DAYS.map((x, i) => ({ x, y: ((i * 3) % 7) + 2 })) }] },
  hbar: { kind: "bar", x_type: "category", horizontal: true, series: [{ name: "Models", points: [{ x: "auth", y: 5 }, { x: "blog", y: 3 }, { x: "shop", y: 8 }, { x: "admin", y: 2 }] }], view_all_url: "/admin/app/system/plugins", view_all_label: "Open plugins" },
  gauge: { kind: "radial", tracks: [{ label: "Applied", value: 92 }], status: { tone: "warning", text: "2 waiting" }, view_all_url: "/admin/app/system/databases", view_all_label: "Open databases" },
  feed: { kind: "feed", items: [{ actor: "", verb: "updated", object: "Post 1", object_link: "/admin/app/models/cpost?record=1", at: "2026-12-23T10:00:00Z" }, { actor: "Mary Nyaboga", verb: "created", object: "Post 2", at: "2026-12-22T09:00:00Z" }], view_all_url: "/admin/app/system/audit", view_all_label: "Open audit log" },
};

/**
 * Every row's pinned action buttons (the pencil, the "⋯") sit inside the table's visible area and are what a click at their centre
 * reaches. The clipped column this guards against had the "⋯" at 1240-1276px in a table that ended at 1247px, so a click landed on the
 * page behind it, and the actions were reachable only after scrolling the table fully right.
 */
const ROW_ACTIONS_REACHABLE = `(() => {
  const problems = [];
  const table = document.querySelector("[data-slot=table-container]") ?? document.querySelector("table")?.parentElement;
  const area = table?.getBoundingClientRect();
  const buttons = [...document.querySelectorAll("tbody td:last-child button, tbody td:last-child a[aria-label^='Edit']")];
  if (!area || buttons.length === 0) return ["no row action buttons found on the list"];
  for (const button of buttons.slice(0, 6)) {
    const box = button.getBoundingClientRect();
    const label = button.getAttribute("aria-label") ?? button.textContent;
    if (box.left < area.left - 0.5 || box.right > area.right + 0.5) problems.push(label + " is outside the table: " + Math.round(box.left) + "-" + Math.round(box.right) + "px in " + Math.round(area.left) + "-" + Math.round(area.right) + "px");
    const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
    if (!hit || !(button === hit || button.contains(hit))) problems.push(label + " is covered at its centre by " + (hit?.tagName ?? "nothing"));
  }
  return problems;
})()`;

/** An audit entry whose values are long unbroken text (a nanosecond timestamp, a UUID): the worst case for the change table's width. */
const AUDIT_ROW = {
  id: 1,
  at: "2026-12-23T13:03:31.400834300Z",
  action: "create",
  actor: null,
  model: { table: "cpost", label: "Posts", target: "model" },
  record: { table: "cpost", id: "1", label: "First post", exists: true, target: "model" },
  source: "admin",
  scope: null,
  erased: false,
  after_unavailable: false,
  fields: ["created_at", "updated_at", "token"],
  field_labels: ["Created at", "Updated at", "Token"],
};
const AUDIT_ENTRY = {
  ...AUDIT_ROW,
  changes: [
    { field: "created_at", label: "Created at", before: null, after: "2026-12-23T13:03:31.400834300Z" },
    { field: "updated_at", label: "Updated at", before: "2026-12-22T09:00:00.123456789Z", after: "2026-12-23T13:03:31.400834300Z" },
    { field: "token", label: "Token", before: null, after: "3f9a1c2e-7b4d-4e8a-9c01-5d2f6a7b8c90" },
  ],
};

/**
 * The audit entry opens in the wide right sheet the records use, and the list keeps its full width behind it (it was squeezed to two
 * thirds by a panel beside it). The sheet is wide enough to read, its change table stays inside it with no cell cut off, and the page
 * does not scroll sideways (a table ran 62px past its panel at 1280px).
 */
const AUDIT_SHEET_FITS = `(() => {
  const problems = [];
  const page = document.documentElement;
  if (page.scrollWidth > page.clientWidth + 1) problems.push("the page scrolls sideways: " + page.scrollWidth + "px of content in " + page.clientWidth + "px");
  const sheet = document.querySelector("[role=dialog]");
  if (!sheet) return problems.concat(["the entry did not open in a sheet"]);
  const box = sheet.getBoundingClientRect();
  if (box.width < 600) problems.push("the sheet is only " + Math.round(box.width) + "px wide: it should be as wide as the record sheet");
  const table = [...sheet.querySelectorAll("table")].find((t) => t.querySelector("th")?.textContent === "Field");
  if (!table) return problems.concat(["the change table was not found in the sheet"]);
  const t = table.getBoundingClientRect();
  if (t.right > box.right + 0.5) problems.push("the change table runs " + Math.round(t.right - box.right) + "px past its sheet");
  for (const cell of table.querySelectorAll("td")) if (cell.scrollWidth > cell.clientWidth + 1) problems.push("a value is cut off in its cell: " + JSON.stringify(cell.textContent.slice(0, 40)));
  const main = document.querySelector("main");
  const list = main && [...main.querySelectorAll("table")].find((t) => t.querySelector("th")?.textContent?.startsWith("When"));
  if (!main || !list) problems.push("the list behind the sheet was not found");
  else {
    const inner = main.getBoundingClientRect().width;
    if (list.getBoundingClientRect().width < inner * 0.9) problems.push("the list is " + Math.round(list.getBoundingClientRect().width) + "px of " + Math.round(inner) + "px: it should keep its full width behind the sheet");
  }
  return problems;
})()`;

// -- the screens, and what to do on each --------------------------------------------------------------------------
const wait = (ms) => ({ wait: ms });
const press = (key) => ({ keydown: key });
const click = (selector) => ({ click: selector });
/** Click the button (or radio) in the open sheet whose text is exactly this: the sheet's Edit toggle has no selector of its own. */
const clickText = (text) => ({ clickText: text });
/** Give the first file input the generated PNG, the way a person choosing a file does (Chrome fires the input and change events). */
const chooseFile = (selector) => ({ choose: selector });
/** A real mouse click at the element's centre (the browser focuses what is clicked, which a synthetic `click` event does not). */
const realClick = (selector) => ({ realClick: selector });
/** A real key press, sent to whatever has focus (only Escape is mapped: the protocol wants its virtual key code). */
const realKey = (key) => ({ realKey: key });
/** A real mouse click on the first button or menu item whose text is exactly `text` (a Radix menu opens on a real pointer, and its items live outside the dialog). */
const realClickText = (text) => ({ realClickText: text });
/** Click the element, then type into it (the text is inserted as typed text is, into whatever the click focused). */
const realType = (selector, text) => ({ realType: [selector, text] });
const KEY_CODES = { Escape: 27 };
/** No chart label reads "NaN", "undefined" or "Infinity": a formatter given the wrong kind of value (a number formatter on category names) prints that. */
const NO_BROKEN_LABELS = `(() => [...document.querySelectorAll("svg text")].map((t) => t.textContent.trim()).filter((text) => /^(NaN|undefined|Infinity|-Infinity|null)$/.test(text)).slice(0, 3).map((text) => "a chart label reads " + JSON.stringify(text)))()`;

/** The search box, Filter and View are one height: a 36px box beside 32px buttons reads as a mistake. */
const TOOLBAR_CONTROLS_ALIGNED = `(() => {
  const heights = [
    ["Search this list", document.querySelector("input[aria-label='Search this list']")],
    ["Filter", [...document.querySelectorAll("button")].find((b) => b.textContent.trim().startsWith("Filter"))],
    ["View options", document.querySelector("button[aria-label='View options']")],
  ].map(([name, el]) => [name, el ? Math.round(el.getBoundingClientRect().height) : null]);
  const missing = heights.filter(([, h]) => h === null).map(([name]) => name + " not found");
  const distinct = new Set(heights.map(([, h]) => h));
  return missing.length ? missing : distinct.size === 1 ? [] : ["toolbar controls differ in height: " + heights.map(([n, h]) => n + " " + h + "px").join(", ")];
})()`;

/** The View menu's two headings read as headings (small, muted), not as a third and fourth menu item. */
const MENU_LABELS_QUIET = `(() => {
  const labels = [...document.querySelectorAll("[data-slot=dropdown-menu-label]")];
  if (labels.length === 0) return ["no menu headings found"];
  return labels.flatMap((label) => {
    const style = getComputedStyle(label);
    const item = document.querySelector("[role=menuitemradio], [role=menuitemcheckbox], [role=menuitem]");
    const itemStyle = item ? getComputedStyle(item) : null;
    const problems = [];
    if (parseFloat(style.fontSize) > 12.5) problems.push("heading " + JSON.stringify(label.textContent) + " is " + style.fontSize + ", it should be 12px");
    if (itemStyle && style.color === itemStyle.color) problems.push("heading " + JSON.stringify(label.textContent) + " is the same colour as the items (" + style.color + ")");
    return problems;
  });
})()`;

/**
 * A chosen image is drawn into a canvas, because the strict policy (`default-src 'self'`) forbids an image from a `blob:` or `data:`
 * address. After a file is chosen: the facts line gives the width and height the browser read from the file, the canvas is on screen,
 * the pixel at its centre is the picture's colour (so it is the chosen file and not a placeholder), and no image points at a blob: or data: address.
 */
const FILE_PICK_DRAWN = `(() => {
  const problems = [];
  const canvas = document.querySelector("[role=group] canvas");
  const group = canvas?.closest("[role=group]");
  if (!canvas || !group) return ["no chosen-image row with a canvas was found: the file was not taken, or the row did not draw it"];
  if (!group.textContent.includes("PNG, ${PICK_WIDTH} by ${PICK_HEIGHT}")) problems.push("the facts line does not give the picture's size: " + JSON.stringify(group.textContent));
  const box = canvas.getBoundingClientRect();
  if (box.width < 8 || box.height < 8) problems.push("the canvas is not on screen (" + Math.round(box.width) + " by " + Math.round(box.height) + ")");
  const { width, height } = canvas;
  const centre = canvas.getContext("2d").getImageData(Math.floor(width / 2), Math.floor(height / 2), 1, 1).data;
  if (!(centre[3] > 0 && centre[0] > 150 && centre[1] < 100)) problems.push("the canvas centre is not the chosen picture's colour: rgba(" + [...centre].join(",") + ")");
  for (const img of group.querySelectorAll("img")) if (/^(blob|data):/.test(img.getAttribute("src") ?? "")) problems.push("an image points at " + img.getAttribute("src").slice(0, 24));
  return problems;
})()`;

/**
 * Closing the record sheet puts focus back on the row link that opened it (it fell to <body>: the sheet has no trigger, and a modal Dialog
 * returns focus to its trigger only). The sheet is closed, and the active element is that very link.
 */
const FOCUS_BACK_ON_ROW = `(() => {
  const row = document.querySelector("a[href$='?record=1']");
  if (!row) return ["the row link was not found"];
  const problems = [];
  if (document.querySelector("[role=dialog]")) problems.push("the sheet is still open");
  const now = document.activeElement;
  if (now !== row) problems.push("focus is on " + (now ? now.tagName.toLowerCase() + (now.getAttribute("href") ? " " + now.getAttribute("href") : "") : "nothing") + ", not on the row link that opened the sheet");
  return problems;
})()`;

/**
 * W2: a row deleted from its menu leaves the page with the control that held focus. Once the confirm dialog has finished leaving and the list has
 * been drawn again, focus is on the name link of the row that took the deleted row's place, not on <body> (where Chrome puts it: the row's "⋯" and
 * the dialog's disabled confirm button are both gone). Putting the focus code back to doing nothing turns this screen red.
 */
const FOCUS_AFTER_DELETE = `(() => {
  const problems = [];
  if (document.querySelector("[role=alertdialog]")) problems.push("the confirm dialog is still open");
  if (document.querySelector("a[href$='?record=2']")) problems.push("the deleted row is still listed");
  const next = document.querySelector("a[href$='?record=3']");
  if (!next) return [...problems, "the row that took the deleted row's place (record 3) is not listed"];
  const now = document.activeElement;
  if (now !== next) problems.push("focus is on " + (now ? now.tagName.toLowerCase() + (now.getAttribute("href") ? " " + now.getAttribute("href") : "") + (now === document.body ? " (the page)" : "") : "nothing") + ", not on the row link that took the deleted row's place");
  return problems;
})()`;

/** W3: a refused save puts focus on the first field the server refused (here Views), not on Save. */
const FOCUS_ON_REFUSED_FIELD = `(() => {
  const now = document.activeElement;
  if (!now || now.getAttribute("aria-invalid") !== "true") return ["focus is on " + (now ? now.tagName.toLowerCase() + (now.getAttribute("type") ? "[" + now.getAttribute("type") + "]" : "") : "nothing") + ", not on the field the server refused"];
  const label = (now.labels && now.labels[0] ? now.labels[0].textContent : "").trim();
  return /^Views/.test(label) ? [] : ["focus is on the " + JSON.stringify(label) + " field, not on Views"];
})()`;

/**
 * Every table widget fits its card, keeps every row on one line and cuts a long value to its column (D6, D7, D8). A text column has no width
 * of its own (its block is `line-clamp-1 break-all min-w-16`) and every other column is as wide as its content (`w-px`), so the guarantee is:
 * when the card has room for the floors (a text column's 4rem plus its padding, each other column's laid-out width, no column under its own
 * heading), the table fits it and does not scroll sideways. A card narrower than the floors scrolls inside its own `overflow-x-auto`
 * wrapper, which is that wrapper's job, so it is not a failure here. Also measured: every row is 37px, no heading wraps, and a value too long
 * for its column is really cut (a clamped block overflows its height) and carries its full text in a title.
 */
const TABLE_WIDGETS_FIT = `(() => {
  const problems = [];
  const wrappers = [...document.querySelectorAll("main div.overflow-x-auto")].filter((wrapper) => wrapper.querySelector(":scope > table"));
  if (wrappers.length < 4) return ["expected the four table tiles (Recent, Recent posts, Recent orders, Recent signups), found " + wrappers.length];
  const rem = parseFloat(getComputedStyle(document.documentElement).fontSize);
  for (const wrapper of wrappers) {
    const name = (wrapper.closest("section[aria-label]")?.getAttribute("aria-label") ?? "a table tile").trim();
    const table = wrapper.querySelector(":scope > table");
    const heads = [...table.querySelectorAll("thead th")];
    const rows = [...table.querySelectorAll("tbody tr")];
    const cells = [...rows[0].querySelectorAll("td")];
    let floors = 0;
    heads.forEach((th, i) => {
      const style = getComputedStyle(cells[i]);
      const padding = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
      const range = document.createRange();
      range.selectNodeContents(th);
      const heading = range.getBoundingClientRect().width + padding;
      const own = th.dataset.kind === "text" ? 4 * rem + padding : cells[i].getBoundingClientRect().width;
      floors += Math.max(own, heading);
      if (th.getBoundingClientRect().height > 36.5) problems.push(name + ": the heading " + JSON.stringify(th.textContent) + " wraps (it is " + Math.round(th.getBoundingClientRect().height) + "px tall)");
    });
    const room = wrapper.clientWidth;
    if (room >= floors + 0.5 && wrapper.scrollWidth > room) problems.push(name + ": there is room for the floors (" + Math.round(floors) + "px of " + room + "px) but the table is " + (wrapper.scrollWidth - room) + "px wider than its card");
    const heights = rows.map((row) => Math.round(row.getBoundingClientRect().height));
    if (heights.some((height) => height !== 37)) problems.push(name + ": rows are not all 37px: " + heights.join("px, ") + "px");
    const long = [...table.querySelectorAll("td [title]")].find((el) => el.getAttribute("title").length > 150);
    if (name !== "Recent signups") {
      if (!long) problems.push(name + ": no value carries its full text in a title");
      else if (long.scrollHeight <= long.clientHeight + 0.5) problems.push(name + ": the long value was not cut: it fits its cell");
    }
  }
  return problems;
})()`;

/**
 * Two text columns give up width by what each can spare (D8, Designer's lab, Chrome): a short username stays whole while the longer email
 * is the one cut, and when the card has room for both, neither is. The natural width of each value is measured on an off-screen copy that
 * may not wrap, so the check knows whether the card can hold them without being told a width.
 */
const TEXT_COLUMNS_SHARE_BY_NEED = `(() => {
  const wrapper = [...document.querySelectorAll("main div.overflow-x-auto")].find((w) => (w.closest("section[aria-label]")?.getAttribute("aria-label") ?? "").trim() === "Recent signups");
  if (!wrapper) return ["the Recent signups tile was not found"];
  const table = wrapper.querySelector(":scope > table");
  const rows = [...table.querySelectorAll("tbody tr")];
  const natural = (el) => {
    const probe = el.cloneNode(true);
    probe.className = "";
    probe.style.cssText = "position:absolute;visibility:hidden;white-space:nowrap;display:inline-block;width:auto";
    el.parentElement.appendChild(probe);
    const width = probe.getBoundingClientRect().width;
    probe.remove();
    return width;
  };
  const cut = (el) => el.scrollHeight > el.clientHeight + 0.5;
  const users = rows.map((row) => row.querySelectorAll("td")[0].querySelector("[title]"));
  const emails = rows.map((row) => row.querySelectorAll("td")[1].querySelector("[title]"));
  const first = rows[0].querySelectorAll("td");
  const pad = (td) => parseFloat(getComputedStyle(td).paddingLeft) + parseFloat(getComputedStyle(td).paddingRight);
  const need = Math.max(...users.map(natural)) + pad(first[0]) + Math.max(...emails.map(natural)) + pad(first[1]) + first[2].getBoundingClientRect().width;
  const problems = [];
  if (users.some(cut)) problems.push("a username is cut: the short text column must stay whole while the long one gives way");
  if (need <= wrapper.clientWidth + 0.5 && emails.some(cut)) problems.push("an email is cut although the card has room for both columns (" + Math.round(need) + "px of " + wrapper.clientWidth + "px)");
  if (need > wrapper.clientWidth + 8 && !emails.some(cut)) problems.push("no email is cut in a card that cannot hold both columns (" + Math.round(need) + "px of " + wrapper.clientWidth + "px)");
  return problems;
})()`;

/**
 * A stored picture the browser cannot load (here: missing from storage, because the mock answers 404 for /media) is the image mark in its
 * own tile, never the browser's broken-image icon, and the row keeps its name and its action. Checked on the stored (not chosen) row.
 */
const STORED_PICTURE_FAILED = `(() => {
  const stored = [...document.querySelectorAll("[role=group]")].filter((group) => !group.querySelector("canvas"));
  if (stored.length === 0) return ["no stored file row was found"];
  return stored.flatMap((group) => {
    const name = group.getAttribute("aria-label") ?? "(row)";
    const problems = [];
    const pictures = [...group.querySelectorAll("img")].filter((img) => img.complete && img.naturalWidth === 0);
    if (pictures.length > 0) problems.push(name + ": a picture that failed to load is still an <img> (the browser's broken-image icon)");
    if (!group.querySelector("svg.lucide-image")) problems.push(name + ": no image mark in the tile of a picture that failed to load");
    if (!group.querySelector("a[href]")) problems.push(name + ": the row lost its name link");
    if (![...group.querySelectorAll("button")].some((b) => b.textContent.trim() === "Replace")) problems.push(name + ": the row lost its Replace action");
    return problems;
  });
})()`;

/** The tab names the page, in the real browser: `document.title` is what the history and a bookmark show, and no jsdom test can see the tab itself. */
const TAB_TITLE = (expected) => `(() => document.title === ${JSON.stringify(expected)} ? [] : ["the tab says " + JSON.stringify(document.title) + ", not " + ${JSON.stringify(expected)}])()`;

/**
 * An address that holds nothing is one screen: a single h1 "Not found", the admin's own sentence and a way back to the dashboard, with
 * no backtick (the server's sentences quote the name in backticks) and no raw name in the breadcrumb.
 */
const NOT_FOUND_SCREEN = `(() => {
  const problems = [];
  const h1s = [...document.querySelectorAll("h1")].map((h) => h.textContent.trim());
  if (h1s.length !== 1 || h1s[0] !== "Not found") problems.push("the h1s are " + JSON.stringify(h1s) + ", not one reading Not found");
  if (!document.body.textContent.includes("There is nothing at this address.")) problems.push("the admin's own sentence is missing");
  if (document.body.textContent.includes("\u0060")) problems.push("a backtick is on screen (the server's sentence leaked)");
  const link = [...document.querySelectorAll("main a")].find((a) => a.textContent.trim() === "Back to the dashboard");
  if (!link) problems.push("no link back to the dashboard");
  const trail = document.querySelector("nav[aria-label=breadcrumb]")?.textContent ?? "";
  if (/nope/.test(trail)) problems.push("the breadcrumb names the raw address: " + JSON.stringify(trail));
  if (!/Not found/.test(trail)) problems.push("the breadcrumb does not say Not found: " + JSON.stringify(trail));
  return problems;
})()`;

/**
 * The dashboard grid answers to its OWN width, not the window's (D8): the sidebar takes 256px of the window, so a window breakpoint made
 * a "4 of 12" tile 219px wide at 1024px. Below 40rem of grid every tile is a full row; from 40rem a tile of span 4 or less is half a row
 * and a wider one is still a full row; from 56rem every tile has its developer's span. Measured: each tile's real width against the
 * width its step gives it (columns share a 16px gap), in the grid the tile sits in.
 */
const DASHBOARD_GRID_STEPS = `(() => {
  const COLS = ${JSON.stringify(Object.fromEntries(CATALOG.map((entry) => [entry.title, entry.default_span.cols])))};
  const tiles = [...document.querySelectorAll("main section[aria-label]")].filter((tile) => COLS[tile.getAttribute("aria-label")] !== undefined);
  if (tiles.length < 10) return ["expected the dashboard's tiles, found " + tiles.length];
  const problems = [];
  for (const tile of tiles) {
    const grid = tile.parentElement;
    const width = grid.getBoundingClientRect().width;
    const gap = parseFloat(getComputedStyle(grid).columnGap);
    const span = (n) => n * ((width - 11 * gap) / 12) + (n - 1) * gap;
    const name = tile.getAttribute("aria-label");
    const cols = COLS[name];
    const want = width < 640 ? 12 : width < 896 ? (cols <= 4 ? 6 : 12) : cols;
    const got = tile.getBoundingClientRect().width;
    if (Math.abs(got - span(want)) > 2) problems.push(name + ": " + Math.round(got) + "px in a grid of " + Math.round(width) + "px, expected " + want + " of 12 (" + Math.round(span(want)) + "px)");
  }
  return problems;
})()`;

/**
 * A saved link in the edit sheet (`#1719`): each link row stays inside itself and inside the sheet at a phone's width, its text is two spans (the start
 * may shrink, the last 20 characters never are cut), and the anchor tells the other site nothing (`rel="noopener noreferrer"`). The page never scrolls sideways.
 */
const LINK_ROW_FITS = `(() => {
  const problems = [];
  const sheet = document.querySelector("[role=dialog]");
  if (!sheet) return ["the sheet is not open"];
  const rows = [...sheet.querySelectorAll("[role=group]")].filter((row) => row.querySelector("a[target=_blank]"));
  if (rows.length < 2) return ["expected the two link rows (avatar and badge), found " + rows.length];
  for (const row of rows) {
    const name = row.getAttribute("aria-label");
    const box = row.getBoundingClientRect();
    if (row.scrollWidth > row.clientWidth + 1) problems.push(name + ": the row is wider than itself (" + row.scrollWidth + "px in " + row.clientWidth + "px)");
    for (const control of row.querySelectorAll("button, a")) {
      const r = control.getBoundingClientRect();
      if (r.right > box.right + 1 || r.left < box.left - 1) problems.push(name + ": " + (control.textContent.trim() || "a control") + " is outside its row");
    }
    const link = row.querySelector("a[target=_blank]");
    const [head, tail] = link.querySelectorAll("span");
    if (!head || !tail) problems.push(name + ": the link text is not in two spans");
    else if (tail.scrollWidth > tail.clientWidth + 1) problems.push(name + ": the last part of the link is cut");
    if (link.getAttribute("rel") !== "noopener noreferrer") problems.push(name + ": the link's rel is " + JSON.stringify(link.getAttribute("rel")));
    if (row.querySelector("img")) problems.push(name + ": a link is drawn as a picture");
  }
  const page = document.documentElement;
  if (page.scrollWidth > page.clientWidth + 1) problems.push("the page scrolls sideways");
  return problems;
})()`;

/** The link box is open with the focus in it (and not the form's own Cancel and Save are the only buttons left). */
const LINK_BOX_OPEN = `(() => {
  const box = document.querySelector("input[aria-label='Link to the file']");
  if (!box) return ["the link box did not open"];
  return document.activeElement === box ? [] : ["the link box is open but does not have the focus"];
})()`;

/** Escape in the link box puts the row back and does NOT close the sheet: a real key, which a Radix dialog listens for on the whole document. */
const LINK_BOX_ESCAPE = `(() => {
  const problems = [];
  if (!document.querySelector("[role=dialog]")) problems.push("Escape in the link box closed the whole sheet");
  if (document.querySelector("input[aria-label='Link to the file']")) problems.push("the link box is still open after Escape");
  return problems;
})()`;

/** A value that is neither a file nor a link: text only. No anchor, no picture, and the reason under it. */
const INVALID_VALUE_IS_TEXT = `(() => {
  const sheet = document.querySelector("[role=dialog]");
  if (!sheet) return ["the sheet is not open"];
  const rows = [...sheet.querySelectorAll("[role=group]")].filter((row) => row.textContent.includes("Not a valid file or link."));
  if (rows.length < 2) return ["expected both columns to hold a value that is neither a file nor a link, found " + rows.length];
  return rows.flatMap((row) => (row.querySelector("a, img") ? [row.getAttribute("aria-label") + ": a value that is neither is an anchor or a picture"] : []));
})()`;

/**
 * Schema v2's mapping card (Designer's pass, S1): the three headings sit in their own columns and the database switch can be
 * clicked. A column span built at runtime is a class Tailwind never emitted, so the row collapsed into its left corner, "Rust"
 * read "R…", and the TypeScript copy icon covered the SQLite button. Then (S3) the Columns table fits its card.
 */
const SCHEMA_MAPPING_DRAWN = `(() => {
  const problems = [];
  const mapping = document.querySelector("section[aria-label='Type mapping']");
  if (!mapping) return ["no type mapping on the Schema screen"];
  for (const name of ["PostgreSQL", "SQLite"]) {
    const button = [...mapping.querySelectorAll("button[aria-pressed]")].find((b) => b.textContent.trim() === name && b.offsetParent !== null);
    if (!button) { problems.push("no visible " + name + " switch"); continue; }
    const box = button.getBoundingClientRect();
    const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
    if (!hit || !(button === hit || button.contains(hit))) problems.push("the " + name + " switch is covered at its centre by " + (hit?.getAttribute("aria-label") ?? hit?.tagName ?? "nothing"));
  }
  for (const title of ["Rust", "SQL", "TypeScript"]) {
    const el = [...mapping.querySelectorAll("div.truncate")].find((d) => d.textContent.trim() === title && d.offsetParent !== null);
    if (!el) problems.push("no visible '" + title + "' heading");
    else if (el.scrollWidth > el.clientWidth + 1) problems.push("the '" + title + "' heading is cut to " + el.clientWidth + "px");
  }
  const columns = document.querySelector("table caption")?.closest("table")?.parentElement;
  const wrapper = [...document.querySelectorAll("table")].find((t) => t.querySelector("caption")?.textContent.startsWith("Columns of"))?.parentElement;
  if (!wrapper) problems.push("no Columns table");
  else if (wrapper.scrollWidth > wrapper.clientWidth + 1) problems.push("the Columns table is " + wrapper.scrollWidth + "px in a " + wrapper.clientWidth + "px card");
  return problems;
})()`;

/**
 * The real `schema.model_ctpost` with fifteen more columns carrying the longest names a real model has (Designer's pass measured
 * them on the shop's Orders: `timestamp_with_timezone_text`, `Option<ForeignKey<Address>>`), so the 1280px fit and the phone
 * checks see the worst case, not a five-column model that fits anyway.
 */
const WIDE_SCHEMA = () => {
  const base = fixture("schema.model_ctpost");
  const extra = Array.from({ length: 15 }, (_, i) => ({
    name: `shipping_address_${i}`,
    rust: { attrs: [], type: "Option<ForeignKey<ShippingAddress>>", target: null },
    sql: { postgres: `"shipping_address_${i}" timestamptz`, sqlite: `"shipping_address_${i}" timestamp_with_timezone_text` },
    sql_note: null,
    ts: "string | null",
    sql_type: { postgres: "timestamp with time zone", sqlite: "timestamp_with_timezone_text" },
    nullable: false,
    key: null,
    default: null,
    notes: ["Where the order goes; set when the customer confirms the cart"],
  }));
  return { ...base, fields: [...base.fields, ...extra] };
};

/** No sideways scroll of the whole page (S2: absolutely positioned screen-reader labels in a table sized the page on a phone). */
const PAGE_NO_SIDEWAYS = `(() => {
  // The document and every container the shell scrolls (the page's own content area, not a table's deliberate scroll box).
  const scrollers = [document.documentElement, document.body, ...document.querySelectorAll("main, [data-slot=sidebar-inset]")];
  const problems = [];
  for (const el of new Set(scrollers)) {
    const overflowX = getComputedStyle(el).overflowX;
    if (overflowX === "hidden" || overflowX === "clip") continue;
    if (el.scrollWidth > el.clientWidth + 1) problems.push("the page scrolls sideways (" + el.tagName.toLowerCase() + "): " + el.scrollWidth + "px of content in " + el.clientWidth + "px");
  }
  return problems;
})()`;

/**
 * The record sheet's header on a phone (SH1): the name has its own row and the controls sit under it. Beside four controls at 390px the name got 79 of
 * the 227px it needs and read "Mecha…", with nothing to hover for the rest.
 */
const SHEET_TITLE_NOT_CUT = `(() => {
  const sheet = document.querySelector("[role=dialog]");
  if (!sheet) return ["the record did not open in a sheet"];
  const title = sheet.querySelector("h2");
  const close = sheet.querySelector("button[aria-label='Close']");
  if (!title || !close) return ["the sheet has no heading or no Close button"];
  const problems = [];
  if (title.scrollWidth > title.clientWidth + 1) problems.push("the name is cut: " + Math.round(title.clientWidth) + "px of the " + Math.round(title.scrollWidth) + "px it needs (" + JSON.stringify(title.textContent) + ")");
  if (close.getBoundingClientRect().top < title.getBoundingClientRect().bottom - 1) problems.push("the controls share the name's row");
  const page = document.documentElement;
  if (page.scrollWidth > page.clientWidth + 1) problems.push("the page scrolls sideways: " + page.scrollWidth + "px of content in " + page.clientWidth + "px");
  return problems;
})()`;

/**
 * A record's History (HS2): every time is one line, and every name after it starts at the same place. A fixed 144px column broke "Dec 24, 2026,
 * 12:09 PM" before the "PM", and a column that is only as wide as its text puts the names 9px apart from row to row.
 */
const HISTORY_TIMES_ONE_LINE = `(() => {
  const times = [...document.querySelectorAll("[role=dialog] time")];
  if (times.length === 0) return ["no times in the history"];
  return times.flatMap((time) => {
    const tall = time.getBoundingClientRect().height;
    const line = parseFloat(getComputedStyle(time).fontSize) * 2;
    return tall > line ? [JSON.stringify(time.textContent) + " wraps: " + Math.round(tall) + "px tall"] : [];
  }).concat((() => {
    const starts = times.map((time) => time.nextElementSibling?.getBoundingClientRect().left ?? -1);
    return Math.max(...starts) - Math.min(...starts) > 1 ? ["the names start at different places: " + starts.map((x) => Math.round(x)).join(", ") + "px"] : [];
  })());
})()`;

/**
 * An inline's editor on a phone (IN4): a text box keeps 144px and a number box 80px, the table scrolls inside its own box (which is positioned, so the labels
 * only a screen reader sees stay inside it), and the page does not scroll sideways. A text box was 41px ("Front view" read "Fr").
 */
const INLINE_INPUTS_KEEP_WIDTH = `(() => {
  const table = [...document.querySelectorAll("[role=dialog] table")].find((t) => t.querySelector("caption")?.textContent === "CFolder files");
  if (!table) return ["the inline's table was not found in the sheet"];
  const problems = [];
  const inputs = [...table.querySelectorAll("input")].filter((input) => input.type === "text" || input.type === "number");
  if (inputs.length === 0) problems.push("no text or number box in the inline's rows");
  for (const input of inputs) {
    const wide = input.getBoundingClientRect().width;
    const least = input.type === "number" ? 80 : 144;
    if (wide < least - 1) problems.push("a " + input.type + " box is " + Math.round(wide) + "px wide, " + least + "px is the least (" + JSON.stringify(input.getAttribute("aria-label") ?? input.id) + ")");
  }
  const box = table.parentElement;
  if (getComputedStyle(box).position !== "relative") problems.push("the table's scroll box is not positioned: its screen-reader labels would sit outside it");
  if (box.scrollWidth <= box.clientWidth) problems.push("the table fits without scrolling at 390px: the screen no longer shows the case this check is for");
  return problems;
})()`;

/**
 * The pager on a phone (PG1): Previous, "Page 3 of 8", Next, with no numbered buttons, all inside the window. With 8 pages the numbered row alone was
 * 437px in a 390px window and Next was out of reach.
 */
const PAGER_IS_COMPACT = `(() => {
  const nav = document.querySelector("nav[aria-label=pagination]");
  if (!nav) return ["no pager on the list"];
  const problems = [];
  const text = nav.textContent.replace(/\\s+/g, " ").trim();
  if (!/Page 3 of 8/.test(text)) problems.push("the pager does not read 'Page 3 of 8': " + JSON.stringify(text));
  if ([...nav.querySelectorAll("button")].some((b) => /^Page \\d+$/.test(b.getAttribute("aria-label") ?? ""))) problems.push("numbered page buttons on a phone");
  for (const name of ["Previous page", "Next page"]) {
    const button = nav.querySelector("button[aria-label='" + name + "']");
    if (!button) problems.push("no " + name + " button");
    else if (button.getBoundingClientRect().right > window.innerWidth) problems.push(name + " is out of the window: right edge " + Math.round(button.getBoundingClientRect().right) + "px of " + window.innerWidth + "px");
  }
  return problems;
})()`;

const SCREENS = [
  // Tall, so every tile is on screen (and in the screenshot) at once.
  { name: "dashboard (every widget kind)", path: "/admin/app/", viewport: [1400, 2600], steps: [wait(3500)], checks: [NO_BROKEN_LABELS, TABLE_WIDGETS_FIT, TEXT_COLUMNS_SHARE_BY_NEED, TAB_TITLE("Dashboard · umbral admin"), DASHBOARD_GRID_STEPS] },
  // The same tiles at the widths Designer measured D7 at: the table must not be wider than its card at any of them.
  ...[[390, false], [768, false], [1024, false], [1152, false], [1280, false], [768, true], [1024, true]].map(([width, collapsed]) => ({
    name: `dashboard grid steps and table widgets at ${width}px${collapsed ? ", sidebar collapsed" : ""}`,
    path: "/admin/app/",
    viewport: [width, 2600],
    collapsed,
    steps: [wait(3500)],
    checks: [DASHBOARD_GRID_STEPS, TABLE_WIDGETS_FIT, TEXT_COLUMNS_SHARE_BY_NEED],
  })),
  { name: "search dialog open", path: "/admin/app/", steps: [wait(1500), press("k"), wait(1200)] },
  { name: "account menu open", path: "/admin/app/", steps: [wait(1500), click("button[aria-label^='Account menu']"), wait(1000)] },
  { name: "model list", path: "/admin/app/models/cpost", steps: [wait(2500)], checks: [ROW_ACTIONS_REACHABLE, TOOLBAR_CONTROLS_ALIGNED, TAB_TITLE("Posts · umbral admin")] },
  // The mock answers 404 for a model it does not know, as the server does: the one Not found screen, titled so in the tab.
  { name: "a model that does not exist", path: "/admin/app/models/nope", steps: [wait(2500)], checks: [NOT_FOUND_SCREEN, TAB_TITLE("Not found · umbral admin")] },
  { name: "schema, a model at 1280px with the sidebar open", path: "/admin/app/system/schema?model=ctpost", viewport: [1280, 1400], steps: [wait(3000)], checks: [SCHEMA_MAPPING_DRAWN, PAGE_NO_SIDEWAYS] },
  { name: "schema, a model on a phone", path: "/admin/app/system/schema?model=ctpost", viewport: [390, 1600], steps: [wait(3000)], checks: [PAGE_NO_SIDEWAYS] },
  { name: "schema, a model that does not exist", path: "/admin/app/system/schema?model=nope", steps: [wait(2500)], checks: [NOT_FOUND_SCREEN, TAB_TITLE("Not found · umbral admin")] },
  { name: "record sheet open", path: "/admin/app/models/cpost?record=1", steps: [wait(3000)] },
  { name: "audit log, entry open in the sheet, at 1280px", path: "/admin/app/system/audit?entry=1", viewport: [1280, 800], steps: [wait(2500)], checks: [AUDIT_SHEET_FITS] },
  { name: "view menu open", path: "/admin/app/models/cpost", steps: [wait(2000), click("button[aria-label='View options']"), wait(1000)], checks: [MENU_LABELS_QUIET] },
  { name: "record sheet closed with Esc, focus back on its row", path: "/admin/app/models/cpost", steps: [wait(2500), realClick("a[href$='?record=1']"), wait(2500), realKey("Escape"), wait(1500)], checks: [FOCUS_BACK_ON_ROW] },
  // K1, the other way in: nothing on the page opened this sheet (a link on another screen, a pasted address), so there is no row to go back to; focus goes to the record's own row.
  { name: "record sheet opened from an address, closed with Esc, focus on the record's row", path: "/admin/app/models/cpost?record=1", steps: [wait(3000), realKey("Escape"), wait(1500)], checks: [FOCUS_BACK_ON_ROW] },
  // W2 in a real browser, with real clicks: the menu, its Delete item, and the confirm dialog's button.
  { name: "row deleted from its menu, focus on the row that took its place", path: "/admin/app/models/cpost", steps: [wait(2500), realClick("button[aria-label='Actions for Post 02']"), wait(600), realClick("[role=menuitem][data-variant=destructive]"), wait(800), realClick("[data-slot=alert-dialog-action]"), wait(2500)], checks: [FOCUS_AFTER_DELETE] },
  // W3 in a real browser: the server refuses Views; the person pressed Save with the mouse.
  { name: "save refused by the server, focus on the field it names", path: "/admin/app/models/cpost?record=1&mode=edit", steps: [wait(3000), realType("input[id$='-views']", "5"), realClick("button[type=submit]"), wait(2000)], checks: [FOCUS_ON_REFUSED_FIELD] },
  // `cprofile` is the contract fixtures' model with image columns (`schema.file_field`, `record.file_descriptor`).
  // `cprofile` records 2 and 3 hold links and values that are neither (`record.file_link`, `record.file_invalid`).
  { name: "saved links in the edit sheet at 390px", path: "/admin/app/models/cprofile?record=2&mode=edit", viewport: [390, 900], steps: [wait(2800)], checks: [LINK_ROW_FITS] },
  // `cpost` record 2 is the contract's record with a long name and times a person reads in a column ("12:09 PM", the widest case).
  { name: "the record sheet's header on a phone (SH1)", path: "/admin/app/models/cpost?record=2", viewport: [390, 900], steps: [wait(2800)], checks: [SHEET_TITLE_NOT_CUT] },
  // The sheet is 461px wide in a 768px window: too narrow for the name beside four controls, though the window is not a phone's.
  { name: "the record sheet's header at 768px (SH1, the sheet's own width)", path: "/admin/app/models/cpost?record=2", viewport: [768, 900], steps: [wait(2800)], checks: [SHEET_TITLE_NOT_CUT] },
  // `cpost` record 3 carries an inline (the contract's `cfolderfile`: a caption, a file) with a number column added, edited on a phone.
  // The pager of a list with several pages (rows per page, then the page buttons) did not wrap: 427px of content in a 380px window at 390px; then with 8
  // pages "Previous 1 2 3 4 5 … 8 Next" alone was 437px (PG1). Page 3 of the mock's 8 pages (`?page=3`, see the list route) is the widest case it draws.
  { name: "a list's pager on a phone, with 8 pages (PG1)", path: "/admin/app/models/cpost?page=3", viewport: [390, 900], steps: [wait(2500)], checks: [PAGE_NO_SIDEWAYS, PAGER_IS_COMPACT] },
  { name: "an inline's inputs on a phone (IN4)", path: "/admin/app/models/cpost?record=3&mode=edit", viewport: [390, 900], steps: [wait(2800)], checks: [PAGE_NO_SIDEWAYS, INLINE_INPUTS_KEEP_WIDTH] },
  { name: "a record's history times stay on one line (HS2)", path: "/admin/app/models/cpost?record=2&mode=history", steps: [wait(2800)], checks: [HISTORY_TIMES_ONE_LINE] },
  { name: "values that are neither a file nor a link", path: "/admin/app/models/cprofile?record=3&mode=edit", steps: [wait(2800)], checks: [INVALID_VALUE_IS_TEXT] },
  { name: "Paste a link opens the box with the focus", path: "/admin/app/models/cprofile?record=2&mode=edit", steps: [wait(2800), realClickText("Replace"), wait(700), realClickText("Paste a link"), wait(700)], checks: [LINK_BOX_OPEN] },
  { name: "Escape in the link box keeps the sheet open", path: "/admin/app/models/cprofile?record=2&mode=edit", steps: [wait(2800), realClickText("Replace"), wait(700), realClickText("Paste a link"), wait(700), realKey("Escape"), wait(700)], checks: [LINK_BOX_ESCAPE] },
  { name: "file row, an image chosen", path: "/admin/app/models/cprofile?record=1", steps: [wait(3000), clickText("Edit"), wait(1500), chooseFile("input[type=file]"), wait(2000)], checks: [FILE_PICK_DRAWN, STORED_PICTURE_FAILED] },
];

// -- the mock server ----------------------------------------------------------------------------------------------
function serve(dist) {
  const json = (res, status, body) => {
    res.writeHead(status, { "content-type": "application/json", "content-security-policy": CSP });
    res.end(JSON.stringify(body));
  };
  const types = { ".js": "text/javascript", ".css": "text/css", ".woff2": "font/woff2", ".svg": "image/svg+xml" };
  const server = createServer((req, res) => {
    const path = (req.url ?? "/").split("?")[0];
    if (path.startsWith(`${BASE}/api/`)) {
      const api = path.slice(`${BASE}/api`.length);
      if (api === "/bootstrap") {
        const boot = fixture("bootstrap.signed_in");
        return json(res, 200, { ...boot, capabilities: { ...boot.capabilities, audit_log: true, system: true }, prefs: { ...boot.prefs, sidebar_collapsed: mock.collapsed } });
      }
      if (api === "/audit") return json(res, 200, { enabled: true, rows: [AUDIT_ROW], page: { page: 1, page_size: 50, total: 1, total_pages: 1 } });
      if (api === "/audit/1") return json(res, 200, AUDIT_ENTRY);
      if (api === "/nav") return json(res, 200, fixture("nav"));
      if (api === "/search") return json(res, 200, { results: [], truncated: false });
      if (api === "/dashboard/catalog") return json(res, 200, CATALOG);
      const widget = /^\/dashboard\/widgets\/(\w+)\/data$/.exec(api);
      if (widget && PAYLOADS[widget[1]]) {
        const key = widget[1];
        return json(res, 200, { key, kind: PAYLOADS[key].kind, title: CATALOG.find((e) => e.key === key).title, payload: PAYLOADS[key], exportable: false, filters: [] });
      }
      if (api === "/models/cpost/schema") return json(res, 200, fixture("schema.cpost"));
      if (api === "/schema/graph") return json(res, 200, fixture("schema.graph"));
      if (api === "/schema/models/ctpost") return json(res, 200, WIDE_SCHEMA());
      if (req.method === "POST" && api === "/models/cpost/actions/delete") {
        let raw = "";
        req.on("data", (chunk) => (raw += chunk)).on("end", () => {
          const ids = JSON.parse(raw || "{}").ids ?? [];
          for (const id of ids) mock.deleted.add(String(id));
          json(res, 200, { result: { kind: "toast", level: "success", message: "Deleted." }, matched: ids.length });
        });
        return;
      }
      if (req.method === "PATCH" && api === "/models/cpost/1") {
        req.resume().on("end", () => json(res, 422, { error: { code: "validation_failed", message: "Some fields need attention.", fields: { views: ["Views cannot be negative."] }, non_field: [] } }));
        return;
      }
      if (api === "/models/cpost") {
        const list = fixture("list.page_1");
        const rows = list.rows.filter((row) => !mock.deleted.has(String(row.id)));
        // `?page=3` is a list of 192 rows in 8 pages, for the pager's widest case on a phone; the rows are the same.
        const third = new URL(req.url ?? "/", "http://mock").searchParams.get("page") === "3";
        const page = third ? { page: 3, page_size: 25, total: 192, total_pages: 8 } : { ...list.page, total: list.page.total - mock.deleted.size };
        return json(res, 200, { ...list, rows, page });
      }
      if (api === "/models/cpost/1") return json(res, 200, fixture("record.detail"));
      if (api === "/models/cpost/1/history") return json(res, 200, fixture("history"));
      if (api === "/models/cpost/3") {
        const doc = fixture("record.detail");
        const inline = fixture("record.inline_files").inlines[0];
        const caption = inline.fields.find((field) => field.name === "caption");
        const position = { ...caption, name: "position", label: "Position", kind: "number", type: "integer", max_length: null, required: false };
        return json(res, 200, { ...doc, label: "Post 03", record: { ...doc.record, id: 3 }, inlines: [{ ...inline, fields: [...inline.fields, position], rows: inline.rows.map((row, i) => ({ ...row, position: i + 1 })) }] });
      }
      if (api === "/models/cpost/2") {
        const doc = fixture("record.detail");
        return json(res, 200, { ...doc, label: "Mechanical Dev Keyboard", record: { ...doc.record, id: 2 } });
      }
      if (api === "/models/cpost/2/history") {
        const history = fixture("history");
        // The fixtures keep an instant as `<timestamp>`; the screen is given real ones (the widest a column holds: a two-digit day and hour, PM).
        return json(res, 200, { ...history, entries: history.entries.map((entry, i) => ({ ...entry, at: i === 0 ? "2026-12-24T21:09:00Z" : "2026-12-23T12:09:00Z" })) });
      }
      if (api === "/models/cprofile/schema") return json(res, 200, fixture("schema.file_field"));
      if (api === "/models/cprofile") return json(res, 200, { ...fixture("list.page_1"), rows: [], row_actions: {}, facets: [], searchable: false, page: { page: 1, page_size: 10, total: 0, total_pages: 1 } });
      if (api === "/models/cprofile/1") return json(res, 200, fixture("record.file_descriptor"));
      if (api === "/models/cprofile/1/history") return json(res, 200, { ...fixture("history"), entries: [] });
      if (api === "/models/cprofile/2") return json(res, 200, fixture("record.file_link"));
      if (api === "/models/cprofile/3") return json(res, 200, fixture("record.file_invalid"));
      if (api === "/models/cprofile/2/history" || api === "/models/cprofile/3/history") return json(res, 200, { ...fixture("history"), entries: [] });
      return json(res, 404, { error: { code: "not_found", message: `mock API has no ${api}` } });
    }
    const rel = path.startsWith(`${BASE}/app/`) ? path.slice(`${BASE}/app/`.length) : null;
    if (rel === null) return json(res, 404, { error: { code: "not_found", message: path } });
    try {
      if (rel && statSync(join(dist, rel)).isFile()) {
        res.writeHead(200, { "content-type": types[extname(rel)] ?? "application/octet-stream", "content-security-policy": CSP });
        return res.end(readFileSync(join(dist, rel)));
      }
    } catch {
      /* not a file: the SPA's index answers every page */
    }
    const boot = JSON.stringify({ adminBase: BASE, appBase: `${BASE}/app`, apiBase: `${BASE}/api` }).replaceAll('"', "&quot;");
    const html = readFileSync(join(dist, "index.html"), "utf8").replace("<!--umbral-admin:bootstrap-->", `<base href="${BASE}/app/">\n<meta name="umbral-admin" content="${boot}">`);
    res.writeHead(200, { "content-type": "text/html; charset=utf-8", "content-security-policy": CSP });
    res.end(html);
  });
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}

// -- Chrome over the DevTools protocol ----------------------------------------------------------------------------
const COLLECT = `window.__csp = [];
document.addEventListener('securitypolicyviolation', (e) => window.__csp.push({ directive: e.violatedDirective, blocked: e.blockedURI,
  source: (e.sourceFile || '').split('/').pop(), line: e.lineNumber, col: e.columnNumber }), true);`;

function findChrome() {
  for (const candidate of [process.env.CHROME, "google-chrome", "google-chrome-stable", "chromium", "chromium-browser"].filter(Boolean)) {
    if (spawnSync(candidate, ["--version"], { stdio: "ignore" }).status === 0) return candidate;
  }
  throw new Error("No Chrome found: install google-chrome or chromium, or set CHROME=/path/to/chrome");
}

async function connect(port) {
  for (let i = 0; i < 100; i += 1) {
    try {
      const tabs = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      const page = tabs.find((tab) => tab.type === "page");
      if (page) return page.webSocketDebuggerUrl;
    } catch {
      /* Chrome is still starting */
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  throw new Error("Chrome did not open its debugging port");
}

function client(url) {
  const socket = new WebSocket(url);
  let id = 0;
  const pending = new Map();
  const listeners = new Map();
  socket.addEventListener("message", (event) => {
    const message = JSON.parse(event.data);
    if (message.id !== undefined) pending.get(message.id)?.(message);
    else listeners.get(message.method)?.(message.params);
  });
  const opened = new Promise((ok) => socket.addEventListener("open", ok));
  return opened.then(() => ({
    call: (method, params = {}) => new Promise((ok) => { id += 1; pending.set(id, ok); socket.send(JSON.stringify({ id, method, params })); }),
    /** Run `handler` for every protocol event of this name (one handler per event). */
    on: (method, handler) => listeners.set(method, handler),
    close: () => socket.close(),
  }));
}

const snippet = (dist, v) => {
  try {
    const line = readFileSync(join(dist, "assets", v.source), "utf8").split("\n")[v.line - 1] ?? "";
    return line.slice(Math.max(0, v.col - 71), v.col + 50);
  } catch {
    return "";
  }
};

// -- main ---------------------------------------------------------------------------------------------------------
const work = mkdtempSync(join(tmpdir(), "umbral-csp-"));
const dist = join(work, "dist");
// The file a person "chooses" in the file-row screen: a solid red PNG, so the canvas can be checked against its colour.
const PICK = join(work, "pick.png");
writeFileSync(PICK, solidPng(PICK_WIDTH, PICK_HEIGHT, [200, 40, 40]));
let chrome;
let server;
/** A real mouse move, press and release at the centre of the element (the browser focuses what is clicked, which a synthetic `click` event does not). */
async function realClickAt(cdp, screenName, selector) {
  const at = (await cdp.call("Runtime.evaluate", { expression: `(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return null; el.scrollIntoView({ block: "center" }); const r = el.getBoundingClientRect(); return JSON.stringify({ x: r.x + r.width / 2, y: r.y + r.height / 2 }); })()`, returnByValue: true })).result.result.value;
  if (!at) throw new Error(`${screenName}: no element matches ${selector}, so there is nothing to click`);
  const { x, y } = JSON.parse(at);
  await cdp.call("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "none" });
  await cdp.call("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 });
  await cdp.call("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
}

let failed = false;
try {
  console.log("building the UI into a scratch directory…");
  const built = spawnSync("npx", ["vite", "build", "--outDir", dist, "--emptyOutDir"], { cwd: ROOT, stdio: ["ignore", "ignore", "inherit"] });
  if (built.status !== 0) throw new Error("vite build failed");

  server = await serve(dist);
  const appPort = server.address().port;
  const debugPort = 9222 + Math.floor(Math.random() * 500);
  chrome = spawn(findChrome(), ["--headless=new", "--disable-gpu", "--no-sandbox", `--user-data-dir=${join(work, "profile")}`, `--remote-debugging-port=${debugPort}`, "--window-size=1400,1000", "about:blank"], { stdio: "ignore" });
  const cdp = await client(await connect(debugPort));
  await cdp.call("Page.enable");
  await cdp.call("Runtime.enable");
  await cdp.call("DOM.enable");
  // A form with unsaved changes asks "Leave site?" when the next screen loads (the leave guard's `beforeunload`). Nobody is here to answer it,
  // and an unanswered dialog stops the page from navigating at all: leave, as a person who pressed "Leave" would.
  cdp.on("Page.javascriptDialogOpening", () => void cdp.call("Page.handleJavaScriptDialog", { accept: true }));
  await cdp.call("Page.addScriptToEvaluateOnNewDocument", { source: COLLECT });
  if (process.env.SHOTS) mkdirSync(process.env.SHOTS, { recursive: true });

  let total = 0;
  for (const screen of SCREENS) {
    const [width, height] = screen.viewport ?? [1400, 1000];
    mock.collapsed = screen.collapsed === true;
    mock.deleted.clear();
    await cdp.call("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
    await cdp.call("Page.navigate", { url: `http://127.0.0.1:${appPort}${screen.path}` });
    for (const step of screen.steps) {
      if (step.wait) await new Promise((r) => setTimeout(r, step.wait));
      if (step.keydown) await cdp.call("Runtime.evaluate", { expression: `document.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(step.keydown)}, ctrlKey: true, bubbles: true }))` });
      // A Radix menu opens on pointerdown, not on click: a bare .click() leaves it shut and the screen measured would be the closed one.
      if (step.clickText) await cdp.call("Runtime.evaluate", { expression: `(() => { const el = [...document.querySelectorAll("[role=dialog] button, [role=dialog] [role=radio]")].find((b) => b.textContent.trim() === ${JSON.stringify(step.clickText)}); if (!el) return; for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]) el.dispatchEvent(new (type.startsWith("pointer") ? PointerEvent : MouseEvent)(type, { bubbles: true, cancelable: true, button: 0, pointerType: "mouse" })); })()` });
      if (step.realClick) await realClickAt(cdp, screen.name, step.realClick);
      if (step.realType) {
        await realClickAt(cdp, screen.name, step.realType[0]);
        await cdp.call("Input.insertText", { text: step.realType[1] });
      }
      if (step.realClickText) {
        const at = (await cdp.call("Runtime.evaluate", { expression: `(() => { const el = [...document.querySelectorAll("[role=dialog] button, [role=menuitem]")].find((b) => b.textContent.trim() === ${JSON.stringify(step.realClickText)}); if (!el) return null; el.scrollIntoView({ block: "center" }); const r = el.getBoundingClientRect(); return JSON.stringify({ x: r.x + r.width / 2, y: r.y + r.height / 2 }); })()`, returnByValue: true })).result.result.value;
        if (!at) throw new Error(`${screen.name}: no button or menu item reads "${step.realClickText}", so there is nothing to click`);
        const { x, y } = JSON.parse(at);
        await cdp.call("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "none" });
        await cdp.call("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 });
        await cdp.call("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
      }
      if (step.realKey) {
        const code = KEY_CODES[step.realKey];
        if (!code) throw new Error(`${screen.name}: no virtual key code for ${step.realKey}`);
        await cdp.call("Input.dispatchKeyEvent", { type: "keyDown", key: step.realKey, code: step.realKey, windowsVirtualKeyCode: code });
        await cdp.call("Input.dispatchKeyEvent", { type: "keyUp", key: step.realKey, code: step.realKey, windowsVirtualKeyCode: code });
      }
      if (step.choose) {
        const { root } = (await cdp.call("DOM.getDocument")).result;
        const { nodeId } = (await cdp.call("DOM.querySelector", { nodeId: root.nodeId, selector: step.choose })).result;
        if (!nodeId) throw new Error(`${screen.name}: no element matches ${step.choose}, so there is nowhere to choose a file`);
        await cdp.call("DOM.setFileInputFiles", { files: [PICK], nodeId });
      }
      if (step.click) await cdp.call("Runtime.evaluate", { expression: `(() => { const el = document.querySelector(${JSON.stringify(step.click)}); if (!el) return; for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]) el.dispatchEvent(new (type.startsWith("pointer") ? PointerEvent : MouseEvent)(type, { bubbles: true, cancelable: true, button: 0, pointerType: "mouse" })); })()` });
    }
    const found = JSON.parse((await cdp.call("Runtime.evaluate", { expression: "JSON.stringify(window.__csp)", returnByValue: true })).result.result.value);
    const h1 = (await cdp.call("Runtime.evaluate", { expression: "document.querySelector('h1')?.textContent ?? '(no h1)'", returnByValue: true })).result.result.value;
    const layout = [];
    for (const expression of screen.checks ?? []) layout.push(...(await cdp.call("Runtime.evaluate", { expression, returnByValue: true })).result.result.value);
    if (process.env.SHOTS) {
      const shot = await cdp.call("Page.captureScreenshot", { format: "png" });
      writeFileSync(join(process.env.SHOTS, `${screen.name.split(" ")[0]}-${SCREENS.indexOf(screen)}.png`), Buffer.from(shot.result.data, "base64"));
    }
    console.log(`\n${found.length === 0 && layout.length === 0 ? "ok " : "FAIL"}  ${screen.name}: ${found.length} violation(s), page h1 ${JSON.stringify(h1)}`);
    for (const problem of layout) console.log(`   layout  ${problem}`);
    const distinct = new Map();
    for (const v of found) {
      const key = `${v.directive} blocked=${v.blocked} from=${v.source}\n        at ...${snippet(dist, v)}...`;
      distinct.set(key, (distinct.get(key) ?? 0) + 1);
    }
    for (const [key, count] of distinct) console.log(`   x${count}  ${key}`);
    total += found.length + layout.length;
  }
  failed = total > 0;
  console.log(failed ? `\n${total} problem(s): violations of ${CSP}, or layout checks above` : `\nno violations under: ${CSP}, and the layout checks hold`);
  cdp.close();
} catch (error) {
  console.error(String(error?.stack ?? error));
  failed = true;
} finally {
  chrome?.kill();
  server?.close();
  rmSync(work, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
