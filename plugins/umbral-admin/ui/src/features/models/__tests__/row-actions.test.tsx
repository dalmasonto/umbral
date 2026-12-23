import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { TableCell } from "@/components/ui/table";
import { ACTIONS_WIDTH } from "@/features/models/data-table";
import { ROW_ACTION_BUTTON } from "@/features/models/row-actions";

/** What a Tailwind spacing class says in pixels: `w-20` and `size-7` are 4px per step, `p-2` is 8px. */
const px = (classes: string, prefix: string): number => {
  const match = new RegExp(`(?:^|\\s)${prefix}-(\\d+(?:\\.\\d+)?)(?:\\s|$)`).exec(classes);
  if (!match) throw new Error(`no ${prefix}-N class in "${classes}"`);
  return Number(match[1]) * 4;
};

describe("the pinned actions column", () => {
  // jsdom has no layout, so this reads the sizes off the classes the table really uses: change one of them without the other
  // and this fails, which is how a clipped "⋯" (a click landing on the page behind it) is caught before a person finds it.
  it("is wide enough for both its buttons and the cell's own padding, so neither hangs out of the pinned cell", () => {
    const padding = px(render(<table><tbody><tr><TableCell /></tr></tbody></table>).container.querySelector("td")!.className, "p");
    const column = px(ACTIONS_WIDTH, "w");
    const buttons = 2 * px(ROW_ACTION_BUTTON, "size");
    expect(column).toBeGreaterThanOrEqual(buttons + 2 * padding);
  });

  it("pins its width: it neither grows nor shrinks with the other columns", () => {
    expect(px(ACTIONS_WIDTH, "w")).toBe(px(ACTIONS_WIDTH, "min-w"));
    expect(px(ACTIONS_WIDTH, "w")).toBe(px(ACTIONS_WIDTH, "max-w"));
  });
});
