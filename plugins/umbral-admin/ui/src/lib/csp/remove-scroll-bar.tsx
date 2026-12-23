/**
 * Stands in for `react-remove-scroll-bar` (an alias in vite.config.ts), which Radix's dialogs, sheets, popovers and menus pull in
 * through `react-remove-scroll`. When one opens, the real component appends an inline `<style>` to the document (the CSS that hides the
 * body's scrollbar and pads for its width), and the production policy (`default-src 'self'`, no `'unsafe-inline'`) blocks that and
 * reports a violation every time.
 *
 * It has nothing to do here: the shell is viewport-tall with its own scrolling pane, so the document never has a scrollbar to hide.
 * The scroll lock itself is JavaScript (`react-remove-scroll` stops wheel and touch scrolling outside the open dialog), and that stays.
 * `react-remove-scroll` imports `RemoveScrollBar` from here and nothing else by this name, so a version that asks for more fails the build.
 */
export function RemoveScrollBar(): null {
  return null;
}
