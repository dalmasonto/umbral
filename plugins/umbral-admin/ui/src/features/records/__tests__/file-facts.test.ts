import { describe, expect, it } from "vitest";
import { fixture } from "@/__tests__/fixtures";
import { acceptedWords, chosenFacts, emptyHint, fileProblem, linkProblem, linkText, middleCut, storedFacts, typeLabel, typedLinkText } from "@/features/records/fields/file-facts";

const MB = 1024 * 1024;

describe("what a file field says about itself", () => {
  it("names a type by its extension, then by its MIME subtype", () => {
    expect(typeLabel("application/pdf", "agreement.pdf")).toBe("PDF");
    expect(typeLabel("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "contract.docx")).toBe("DOCX");
    expect(typeLabel("image/svg+xml", "logo")).toBe("SVG");
    expect(typeLabel("", "noextension")).toBe("File");
  });

  it("says what is accepted in words, from the field's own list", () => {
    expect(acceptedWords(["application/pdf", "image/png"])).toBe("PDF or PNG");
    expect(acceptedWords(["image/png", "image/jpeg", "image/gif"])).toBe("PNG, JPEG or GIF");
    expect(acceptedWords(["image/*"])).toBe("images");
    // Any type: nothing to say.
    expect(acceptedWords([])).toBe("");
    expect(acceptedWords(null)).toBe("");
  });

  it("writes the empty line from the types and the limit, and drops what the field does not set", () => {
    expect(emptyHint({ accept: ["application/pdf", "image/png"], max_size: 10 * MB })).toBe("PDF or PNG, up to 10 MB. Drop one here or choose it.");
    expect(emptyHint({ accept: [], max_size: 10 * MB })).toBe("Up to 10 MB. Drop one here or choose it.");
    expect(emptyHint({ accept: ["image/png"], max_size: null })).toBe("PNG. Drop one here or choose it.");
    expect(emptyHint({})).toBe("Drop one here or choose it.");
  });

  it("refuses a file that is too large or the wrong type, in the sentences the server also uses", () => {
    const field = { accept: ["application/pdf", "image/png"], max_size: 10 * MB };
    expect(fileProblem(field, { name: "big.pdf", type: "application/pdf", size: 14 * MB })).toBe("This file is 14 MB. The limit is 10 MB.");
    expect(fileProblem(field, { name: "a.zip", type: "application/zip", size: 100 })).toBe("This is a ZIP file. Accepted: PDF, PNG.");
    expect(fileProblem(field, { name: "ok.pdf", type: "application/pdf", size: 100 })).toBeNull();
    // Size is checked first: a file that is both is told the one thing to fix.
    expect(fileProblem(field, { name: "big.zip", type: "application/zip", size: 14 * MB })).toContain("The limit is 10 MB");
  });

  it("lets a wildcard cover a family of types, and lets a file whose type the browser cannot tell through to the server", () => {
    expect(fileProblem({ accept: ["image/*"], max_size: null }, { name: "a.webp", type: "image/webp", size: 1 })).toBeNull();
    expect(fileProblem({ accept: ["image/*"], max_size: null }, { name: "a.pdf", type: "application/pdf", size: 1 })).toBe("This is a PDF file. Accepted: images.");
    expect(fileProblem({ accept: ["image/png"], max_size: null }, { name: "mystery", type: "", size: 1 })).toBeNull();
    expect(fileProblem({ accept: [], max_size: null }, { name: "anything.bin", type: "application/octet-stream", size: 1 })).toBeNull();
  });

  it("describes a stored file by type and size, and by type alone when no size was recorded, never '0 KB'", () => {
    expect(storedFacts({ mime: "application/pdf", filename: "agreement.pdf", size: 184 * 1024 })).toBe("PDF, 184 KB");
    expect(storedFacts({ mime: "application/pdf", filename: "agreement-2019.pdf", size: null })).toBe("PDF");
  });

  it("describes a file just chosen with its dimensions between the type and the size when it is an image the browser could read", () => {
    const file = { name: "dalmas.png", type: "image/png", size: 212 * 1024 };
    expect(chosenFacts(file, { width: 640, height: 480 })).toBe("PNG, 640 by 480, 212 KB");
    expect(chosenFacts(file, null)).toBe("PNG, 212 KB");
  });
});

describe("a field that takes a link says so where it is empty", () => {
  it("adds the link to the line under an empty field, and only when the field takes one", () => {
    expect(emptyHint({ accept: ["application/pdf", "image/png"], max_size: 10 * MB, takes_link: true })).toBe("PDF or PNG, up to 10 MB. Drop one here, choose it, or paste a link.");
    expect(emptyHint({ accept: [], max_size: null, takes_link: true })).toBe("Drop one here, choose it, or paste a link.");
    expect(emptyHint({ accept: ["image/png"], max_size: null, takes_link: false })).toBe("PNG. Drop one here or choose it.");
  });
});

describe("whether a pasted link can be kept, in the server's own sentences and its own order", () => {
  it("keeps an https link with a host, whatever the case of its scheme", () => {
    for (const link of ["https://files.club.example/agreements/agreement-mbr-01042.pdf", "https://youtube.com/watch?v=3fClubTour0", "HTTPS://Example.com/x", "https://example.com", "https://example.com:8443/a#b"]) {
      expect(linkProblem(link), link).toBeNull();
    }
  });

  it("any other scheme, and no scheme at all, must start with https://", () => {
    for (const link of ["http://files.club.example/agreement.pdf", "javascript:alert(1)", "data:text/html,<b>x</b>", "ftp://example.com/x", "example.com/x", "//example.com/x", "https:/example.com"]) {
      expect(linkProblem(link), link).toBe("The link must start with https://");
    }
  });

  it("is the sentence the server sends for the same link", () => {
    // The refused fixture is a real answer: the avatar link there is `http://…`, and the client must say the same thing before it is sent.
    const sentence = (fixture("record.link_refused").body as { error: { fields: { avatar: string[] } } }).error.fields.avatar[0];
    expect(linkProblem("http://img.example.com/x.png")).toBe(sentence);
  });

  it("an address with nothing after https:// is not a link", () => {
    for (const link of ["https://", "https:///x", "https://?q=1", "https://#top", "https://:443", "https://@example.com"]) expect(linkProblem(link), link).toBe("This is not a link.");
  });

  it("a user name or a password in it is refused: that is how a link hides where it goes", () => {
    for (const link of ["https://user:secret@example.com/x", "https://user@example.com/x"]) expect(linkProblem(link), link).toBe("The link must not contain a user name or password.");
  });

  it("spaces, control characters and backslashes are refused, and so is a link over 2048 bytes", () => {
    expect(linkProblem("https://example.com/a b")).toBe("The link must not contain spaces or control characters.");
    expect(linkProblem("https://example.com/a\tb")).toBe("The link must not contain spaces or control characters.");
    expect(linkProblem("https://example.com\\x")).toBe("The link must not contain a backslash.");
    expect(linkProblem(`https://example.com/${"a".repeat(2040)}`)).toBe("The link must be at most 2048 characters long.");
    expect(linkProblem(`https://example.com/${"a".repeat(2000)}`)).toBeNull();
    // The limit is in BYTES, as the server counts them: 700 three-byte characters are 2100 bytes in 700 characters.
    expect(linkProblem(`https://example.com/${"\u20ac".repeat(700)}`)).toBe("The link must be at most 2048 characters long.");
  });
});

describe("how a link reads in its row", () => {
  it("is the site from `host`, then the rest of the address from `url`, without a lone trailing slash", () => {
    expect(linkText({ url: "https://youtube.com/watch?v=3fClubTour0", host: "youtube.com" })).toBe("youtube.com/watch?v=3fClubTour0");
    expect(linkText({ url: "https://files.club.example/agreements/a.pdf#page=2", host: "files.club.example" })).toBe("files.club.example/agreements/a.pdf#page=2");
    expect(linkText({ url: "https://example.com/", host: "example.com" })).toBe("example.com");
    expect(linkText({ url: "https://example.com", host: "example.com" })).toBe("example.com");
  });

  it("takes the site from the server's `host` (lower-cased, ASCII), not from what was typed", () => {
    expect(linkText({ url: "https://Exämple.com/x", host: "xn--exmple-cua.com" })).toBe("xn--exmple-cua.com/x");
    // The start is the server's `host` and the rest is the address's: the row never re-derives the site from the address text (Builder #17888).
    expect(linkText({ url: "https://a.example.com/x?y=1", host: "b.example.com" })).toBe("b.example.com/x?y=1");
  });

  it("a link typed and not saved yet is its address without https://", () => {
    expect(typedLinkText("https://files.club.example/agreements/agreement-mbr-01042.pdf")).toBe("files.club.example/agreements/agreement-mbr-01042.pdf");
    expect(typedLinkText("HTTPS://Example.com")).toBe("Example.com");
  });

  it("is cut in the middle: the start may shrink, the last 20 characters never do", () => {
    expect(middleCut("files.club.example/agreements/agreement-mbr-01042.pdf")).toEqual(["files.club.example/agreements/agr", "eement-mbr-01042.pdf"]);
    expect(middleCut("youtube.com")).toEqual(["youtube.com", ""]);
    expect(middleCut("12345678901234567890")).toEqual(["12345678901234567890", ""]);
    expect(middleCut("012345678901234567890")[1]).toHaveLength(20);
  });
});
