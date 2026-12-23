/**
 * The login screen's backdrop from the design surface (`/admin/login`): a hairline grid fading toward the
 * edges, soft primary and chart glows, concentric "umbra" rings and crosshair ticks. Every colour is a design
 * token, so it follows the theme. The SVG attributes are presentation attributes, not a `style` attribute,
 * so it is fine under the strict CSP.
 */
export function AuthBackdrop() {
  return (
    <div className="pointer-events-none fixed inset-0 z-0 overflow-hidden" aria-hidden="true">
      <svg className="h-full w-full" viewBox="0 0 1440 900" preserveAspectRatio="xMidYMid slice" fill="none">
        <defs>
          <pattern id="umbra-grid" width="64" height="64" patternUnits="userSpaceOnUse">
            <path d="M 64 0 L 0 0 0 64" stroke="var(--border)" strokeWidth="1" strokeOpacity="0.48" />
          </pattern>
          <pattern id="umbra-dots" width="32" height="32" patternUnits="userSpaceOnUse">
            <circle cx="1" cy="1" r="0.9" fill="var(--muted-foreground)" fillOpacity="0.22" />
          </pattern>
          <radialGradient id="umbra-grid-fade" cx="50%" cy="42%" r="62%">
            <stop offset="0%" stopColor="white" stopOpacity="0.95" />
            <stop offset="58%" stopColor="white" stopOpacity="0.45" />
            <stop offset="100%" stopColor="white" stopOpacity="0" />
          </radialGradient>
          <mask id="umbra-fade-mask">
            <rect width="1440" height="900" fill="url(#umbra-grid-fade)" />
          </mask>
          <radialGradient id="umbra-glow-primary" cx="50%" cy="22%" r="48%">
            <stop offset="0%" stopColor="var(--primary)" stopOpacity="0.16" />
            <stop offset="55%" stopColor="var(--primary)" stopOpacity="0.04" />
            <stop offset="100%" stopColor="var(--primary)" stopOpacity="0" />
          </radialGradient>
          <radialGradient id="umbra-glow-secondary" cx="82%" cy="82%" r="36%">
            <stop offset="0%" stopColor="var(--chart-2)" stopOpacity="0.09" />
            <stop offset="100%" stopColor="var(--chart-2)" stopOpacity="0" />
          </radialGradient>
          <linearGradient id="umbra-arc-stroke" x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stopColor="var(--primary)" stopOpacity="0.38" />
            <stop offset="50%" stopColor="var(--border)" stopOpacity="0.6" />
            <stop offset="100%" stopColor="var(--chart-2)" stopOpacity="0.25" />
          </linearGradient>
        </defs>

        <rect width="1440" height="900" fill="url(#umbra-glow-primary)" />
        <rect width="1440" height="900" fill="url(#umbra-glow-secondary)" />

        <g mask="url(#umbra-fade-mask)">
          <rect width="1440" height="900" fill="url(#umbra-grid)" />
          <rect width="1440" height="900" fill="url(#umbra-dots)" />
        </g>

        <g>
          <circle cx="720" cy="430" r="290" stroke="url(#umbra-arc-stroke)" strokeWidth="1.2" strokeOpacity="0.7" />
          <circle cx="720" cy="430" r="420" stroke="var(--border)" strokeWidth="1" strokeDasharray="4 6" strokeOpacity="0.65" />
          <circle cx="720" cy="430" r="560" stroke="var(--border)" strokeWidth="1" strokeOpacity="0.4" />
          <circle cx="764" cy="396" r="350" stroke="var(--primary)" strokeWidth="1" strokeOpacity="0.22" />
        </g>

        <g stroke="var(--border)" strokeWidth="1" strokeOpacity="0.45">
          <line x1="0" y1="430" x2="430" y2="430" />
          <line x1="1010" y1="430" x2="1440" y2="430" />
          <line x1="192" y1="0" x2="192" y2="900" strokeOpacity="0.25" />
          <line x1="1248" y1="0" x2="1248" y2="900" strokeOpacity="0.25" />
        </g>

        <g stroke="var(--primary)" strokeWidth="1.25" strokeOpacity="0.55" strokeLinecap="round">
          <path d="M 186 192 H 198 M 192 186 V 198" />
          <path d="M 1242 192 H 1254 M 1248 186 V 198" />
          <path d="M 186 704 H 198 M 192 698 V 710" />
          <path d="M 1242 704 H 1254 M 1248 698 V 710" />
          <path d="M 424 430 H 436 M 430 424 V 436" />
          <path d="M 1004 430 H 1016 M 1010 424 V 436" />
        </g>

        <g>
          <circle cx="515" cy="225" r="3.5" fill="var(--card)" stroke="var(--primary)" strokeWidth="1.5" strokeOpacity="0.7" />
          <circle cx="925" cy="225" r="3" fill="var(--card)" stroke="var(--chart-2)" strokeWidth="1.5" strokeOpacity="0.65" />
          <circle cx="998" cy="542" r="3.5" fill="var(--card)" stroke="var(--primary)" strokeWidth="1.5" strokeOpacity="0.55" />
          <circle cx="442" cy="542" r="3" fill="var(--card)" stroke="var(--border)" strokeWidth="1.5" />
        </g>
      </svg>
    </div>
  );
}
