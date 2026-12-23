import {
  CircleCheckIcon,
  InfoIcon,
  Loader2Icon,
  OctagonXIcon,
  TriangleAlertIcon,
} from "lucide-react"
import { useTheme } from "@/lib/theme-provider"
import { Toaster as Sonner, type ToasterProps } from "sonner"
// Sonner draws itself with a stylesheet it injects as a <style> element when the module loads, which the admin's
// strict policy (`default-src 'self'`) refuses. Its own file, bundled with ours, is the same rules from a source
// the policy allows; where the injection is allowed the two are identical.
import "sonner/dist/styles.css"

const Toaster = ({ ...props }: ToasterProps) => {
  // Our own provider, not next-themes: one source of truth for the theme.
  const { appearance } = useTheme()

  return (
    <Sonner
      theme={appearance}
      className="toaster group"
      icons={{
        success: <CircleCheckIcon className="size-4" />,
        info: <InfoIcon className="size-4" />,
        warning: <TriangleAlertIcon className="size-4" />,
        error: <OctagonXIcon className="size-4" />,
        loading: <Loader2Icon className="size-4 animate-spin" />,
      }}
      style={
        {
          "--normal-bg": "var(--popover)",
          "--normal-text": "var(--popover-foreground)",
          "--normal-border": "var(--border)",
          "--border-radius": "var(--radius)",
        } as React.CSSProperties
      }
      {...props}
    />
  )
}

export { Toaster }
