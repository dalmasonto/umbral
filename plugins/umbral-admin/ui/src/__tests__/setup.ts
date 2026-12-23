/**
 * Test environment for jsdom: Testing Library's DOM matchers plus the browser APIs jsdom lacks that Radix
 * and the shadcn components touch. These are stand-ins for the platform, not behaviour under test.
 * (Lives under `__tests__` so it is not an input to the embedded-dist staleness hash.)
 */
import "@testing-library/jest-dom/vitest";
import { cleanup, configure } from "@testing-library/react";
import { toast } from "sonner";
import { afterEach, vi } from "vitest";

// A toast belongs to the module-level store, not to the Toaster that drew it: a toast still on screen when a test
// ends would be drawn again by the next test's Toaster, and one with no timeout (the warning that waits to be
// dismissed) would be there for every test after it.
afterEach(() => {
  toast.dismiss();
  cleanup();
});

// Test files run in parallel and each renders the whole app, so a CPU-starved worker can take longer than
// Testing Library's one-second default to settle a screen. A longer wait changes nothing a passing test asserts.
configure({ asyncUtilTimeout: 5000 });

/**
 * A desktop-sized window by default: `min-width` queries match, `max-width` ones do not. A test of the narrow layout
 * replaces `window.matchMedia` (see `setNarrowViewport` in the harness).
 */
Object.defineProperty(window, "matchMedia", {
  writable: true,
  value: (query: string): MediaQueryList => ({
    matches: /\(min-width/.test(query),
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
    dispatchEvent: () => false,
  }),
});

class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
vi.stubGlobal("ResizeObserver", ResizeObserverStub);

Element.prototype.scrollIntoView ??= () => {};
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.setPointerCapture ??= () => {};
Element.prototype.releasePointerCapture ??= () => {};
