/**
 * A label (a model's name, "Coupon products") as it reads in the middle of a sentence ("View coupon products for this
 * product"). Only the first letter goes lower case, and only when the label starts like an ordinary word: a label that
 * opens with an acronym or a proper noun ("API tokens", "OAuth tokens", "USD prices", "iPhone cases") keeps its capitals,
 * because lower-casing the whole label would turn them into "api tokens".
 */
export function inProse(label: string): string {
  const [first, second] = label;
  if (first === undefined) return label;
  // "API": the second letter is also a capital, so the first is part of an acronym. "OAuth", "USD", "NASA": same.
  if (second !== undefined && second !== second.toLowerCase()) return label;
  return first.toLowerCase() + label.slice(1);
}
