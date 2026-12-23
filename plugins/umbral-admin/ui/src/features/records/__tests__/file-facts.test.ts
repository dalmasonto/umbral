import { describe, expect, it } from "vitest";
import { acceptedWords, chosenFacts, emptyHint, fileProblem, storedFacts, typeLabel } from "@/features/records/fields/file-facts";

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
