// Runs before first paint (a blocking <script src>, so it is CSP-safe) to apply the saved theme and
// avoid a flash of the wrong one. The format is written by `storeTheme` in src/lib/theme.ts.
(function () {
  var root = document.documentElement;
  var theme = null;
  var dark = false;
  try {
    var saved = JSON.parse(window.localStorage.getItem("umbral-admin-theme") || "null");
    if (saved && typeof saved.theme === "string") {
      theme = saved.theme;
      dark = saved.dark === true;
    }
  } catch (error) {
    // Unreadable saved value: fall through to the system theme. The React provider reports it.
  }
  if (theme === null) {
    dark = window.matchMedia("(prefers-color-scheme: dark)").matches;
    theme = dark ? "dark" : "light";
  }
  root.setAttribute("data-theme", theme);
  root.classList.toggle("dark", dark);
})();
