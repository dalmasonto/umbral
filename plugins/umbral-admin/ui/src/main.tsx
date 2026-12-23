import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { RouterProvider, createBrowserRouter } from "react-router";
import "./index.css";
import { AppProviders, createServices } from "./app/services";
import { routes } from "./app/routes";
import { readBootstrap } from "./lib/bootstrap";

const rootEl = document.getElementById("root");
if (!rootEl) throw new Error("index.html has no #root element");

try {
  const page = readBootstrap();
  const services = createServices(page);
  // `appBase` is where this app is mounted (`/admin/app`; empty in `npm run dev`), so links and the URL bar
  // agree with the server's routes whatever `AdminPlugin::at(..)` says.
  const router = createBrowserRouter(routes, { basename: page.appBase || "/" });
  createRoot(rootEl).render(
    <StrictMode>
      <AppProviders services={services}>
        <RouterProvider router={router} />
      </AppProviders>
    </StrictMode>,
  );
} catch (error) {
  // A broken bootstrap means the page was not served by umbral-admin. Say so on screen and in the console:
  // a blank page would hide the real problem. textContent (not innerHTML) on purpose.
  console.error(error);
  rootEl.textContent = `umbral admin could not start: ${error instanceof Error ? error.message : String(error)}`;
  rootEl.style.cssText = "padding:2rem;font-family:system-ui,sans-serif;color:#b91c1c";
}
