import { act, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { renderApp, signedInServer } from "@/__tests__/harness";

// jsdom has neither CodeMirror's layout nor ApexCharts' SVG measurement; what this page owns is the violation list.
vi.mock("@uiw/react-codemirror", () => ({ default: (props: { value: string }) => <textarea aria-label="editor" defaultValue={props.value} /> }));
vi.mock("react-apexcharts", () => ({ default: () => <div data-testid="apex" /> }));
vi.mock("apexcharts/dist/apexcharts.css", () => ({}));

describe("the CSP probe page", () => {
  it("lists a policy violation the browser reports, as it happens", async () => {
    renderApp({ api: signedInServer(), entries: ["/staff/app/csp-probe"] });
    expect(await screen.findByRole("heading", { name: "Content Security Policy probe" })).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("None reported so far");

    act(() => {
      document.dispatchEvent(Object.assign(new Event("securitypolicyviolation"), { violatedDirective: "style-src-elem", blockedURI: "inline", sample: ".cm-editor{...}" }));
    });
    expect(await screen.findByText(/style-src-elem blocked inline/)).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: /Policy violations\s*1/ })).toBeInTheDocument();
  });

  it("is not linked from the sidebar", async () => {
    renderApp({ api: signedInServer(), entries: ["/staff/app/"] });
    await screen.findByRole("link", { name: "Posts" });
    expect(screen.queryByRole("link", { name: /csp/i })).not.toBeInTheDocument();
  });
});
