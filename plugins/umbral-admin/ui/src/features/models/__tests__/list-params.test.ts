import { describe, expect, it } from "vitest";
import { DEFAULT_PAGE_SIZE, listSearch, parseListParams, toApiQuery, withListChange } from "../list-params";

const parse = (search: string) => parseListParams(new URLSearchParams(search));

describe("reading the list state from the URL", () => {
  it("has sensible defaults for an empty URL", () => {
    expect(parse("")).toEqual({
      search: "",
      filters: {},
      sort: null,
      order: "asc",
      page: 1,
      pageSize: DEFAULT_PAGE_SIZE,
      trash: false,
    });
  });

  it("reads every part, with comma-separated filter values", () => {
    expect(parse("search=ada&filter_status=active,overdue&filter_tier=pro&sort=seats&order=desc&page=3&page_size=50&trash=1")).toEqual({
      search: "ada",
      filters: { status: ["active", "overdue"], tier: ["pro"] },
      sort: "seats",
      order: "desc",
      page: 3,
      pageSize: 50,
      trash: true,
    });
  });

  it("reads the canonical bracket form verbatim: a value that contains a comma is one value", () => {
    expect(parse("filter_owner[]=a,b&filter_status[]=active&filter_status[]=overdue").filters).toEqual({ owner: ["a,b"], status: ["active", "overdue"] });
    // Repeated plain parameters are verbatim too; only a single plain one is the old comma list.
    expect(parse("filter_owner=a,b&filter_owner=c").filters).toEqual({ owner: ["a,b", "c"] });
    expect(parse("filter_owner=a,b").filters).toEqual({ owner: ["a", "b"] });
    expect(parse("filter_owner[]=&filter_owner[]=x").filters).toEqual({ owner: ["x"] });
  });

  it("falls back, rather than failing, on malformed values", () => {
    const params = parse("page=banana&page_size=99999&order=sideways&trash=maybe&filter_status=");
    expect(params.page).toBe(1);
    expect(params.pageSize).toBe(200); // the API accepts 1..200
    expect(params.order).toBe("asc");
    expect(params.trash).toBe(false);
    expect(params.filters).toEqual({}); // an empty filter is no filter
    expect(parse("page=0").page).toBe(1);
    expect(parse("page_size=0").pageSize).toBe(1);
  });

  it("uses the model's own page size when the URL has none", () => {
    expect(parseListParams(new URLSearchParams(""), { pageSize: 50 }).pageSize).toBe(50);
    expect(parseListParams(new URLSearchParams("page_size=10"), { pageSize: 50 }).pageSize).toBe(10);
  });
});

describe("writing it back", () => {
  it("leaves out everything that is a default, so the URL stays short and shareable", () => {
    expect(listSearch(parse("")).toString()).toBe("");
    expect(listSearch(parse("page=1&order=asc&page_size=25")).toString()).toBe("");
  });

  it("round trips a full state", () => {
    const url = "search=ada&filter_status=active%2Coverdue&sort=seats&order=desc&page=3&page_size=50&trash=1";
    expect(parse(listSearch(parse(url)).toString())).toEqual(parse(url));
  });

  it("writes each filter value as its own bracket parameter, so a comma inside a value survives the round trip", () => {
    const written = listSearch({ ...parse(""), filters: { owner: ["a,b", "c"], status: ["active"] } });
    expect(written.getAll("filter_owner[]")).toEqual(["a,b", "c"]);
    expect(written.getAll("filter_status[]")).toEqual(["active"]);
    expect(parse(written.toString()).filters).toEqual({ owner: ["a,b", "c"], status: ["active"] });
  });

  it("an order without a sort is meaningless and is dropped", () => {
    expect(listSearch({ ...parse(""), order: "desc" }).toString()).toBe("");
  });
});

describe("what is sent to the API", () => {
  it("is the same vocabulary: search, filter_<field>[], sort, order, page, page_size, trash", () => {
    expect(
      toApiQuery(parse("search=ada&filter_status=active,overdue&sort=seats&order=desc&page=3&page_size=50&trash=1")),
    ).toEqual({
      search: "ada",
      // One parameter per value, never joined into a string.
      "filter_status[]": ["active", "overdue"],
      sort: "seats",
      order: "desc",
      page: 3,
      page_size: 50,
      trash: 1,
    });
  });

  it("omits what is unset", () => {
    expect(toApiQuery(parse(""))).toEqual({ page: 1, page_size: DEFAULT_PAGE_SIZE });
  });
});

describe("changing one part", () => {
  it("goes back to page 1 when the result set changes (search, filters, sort, trash) but not when only the page does", () => {
    const here = new URLSearchParams("page=4");
    expect(withListChange(here, { search: "ada" }).get("page")).toBeNull();
    expect(withListChange(here, { filters: { status: ["active"] } }).get("page")).toBeNull();
    expect(withListChange(here, { sort: "seats" }).get("page")).toBeNull();
    expect(withListChange(here, { trash: true }).get("page")).toBeNull();
    expect(withListChange(here, { page: 5 }).get("page")).toBe("5");
  });

  it("keeps the record Sheet's own parameters, so filtering does not close it", () => {
    const here = new URLSearchParams("record=7&mode=edit&page=2");
    const next = withListChange(here, { search: "ada" });
    expect(next.get("record")).toBe("7");
    expect(next.get("mode")).toBe("edit");
    expect(next.get("search")).toBe("ada");
  });

  it("keeps parameters it does not own", () => {
    expect(withListChange(new URLSearchParams("view=compact"), { search: "x" }).get("view")).toBe("compact");
  });
});
