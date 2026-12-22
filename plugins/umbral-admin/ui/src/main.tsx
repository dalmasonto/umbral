import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./index.css";
import { App } from "./App";
import { readBootstrap } from "./lib/bootstrap";

const rootEl = document.getElementById("root");
if (!rootEl) throw new Error("index.html has no #root element");

try {
  const bootstrap = readBootstrap();
  createRoot(rootEl).render(
    <StrictMode>
      <App bootstrap={bootstrap} />
    </StrictMode>,
  );
} catch (error) {
  // A broken bootstrap means the page was not served by umbral-admin. Say so on screen and in the
  // console: a blank page would hide the real problem. textContent (not innerHTML) on purpose.
  console.error(error);
  rootEl.textContent = `umbral admin could not start: ${error instanceof Error ? error.message : String(error)}`;
  rootEl.style.cssText = "padding:2rem;font-family:system-ui,sans-serif;color:#b91c1c";
}
