import { toast } from "sonner";

/**
 * Copy text and say so. A refusal (no permission, an insecure context) is told to the person with what to do instead, and
 * logged, never swallowed.
 */
export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    toast.success("Copied to the clipboard.");
  } catch (error) {
    console.warn("umbral admin: could not copy to the clipboard", error);
    toast.error("Could not copy. Select the text and copy it yourself.");
  }
}
