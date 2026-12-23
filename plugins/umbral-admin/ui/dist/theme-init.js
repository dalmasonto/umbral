// Runs before first paint (a blocking <script src>, so it is CSP-safe) to apply the saved theme and
// avoid a flash of the wrong one. Mirrors `resolveAppearance` / `applyAppearance` in src/lib/theme.ts; the
// stored format is `{"theme": "light" | "dark" | "system"}`.
(function () {
  var choice = "system";
  try {
    var saved = JSON.parse(window.localStorage.getItem("umbral-admin-theme") || "null");
    if (saved && (saved.theme === "light" || saved.theme === "dark" || saved.theme === "system")) {
      choice = saved.theme;
    }
  } catch (error) {
    // Unreadable saved value: use the default. The React provider reports it.
  }
  var dark = choice === "dark" || (choice === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  var root = document.documentElement;
  root.setAttribute("data-theme", dark ? "dark" : "light");
  root.classList.toggle("dark", dark);
})();
