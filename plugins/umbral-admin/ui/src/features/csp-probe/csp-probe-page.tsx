import { json } from "@codemirror/lang-json";
import CodeMirror from "@uiw/react-codemirror";
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle, DialogTrigger } from "@/components/ui/dialog";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { cartesian, donut } from "@/features/widgets/chart-options";
import { useChartTheme } from "@/features/widgets/use-chart-theme";

const ApexChart = lazy(() => import("@/features/widgets/apex-chart"));

interface Violation {
  directive: string;
  blocked: string;
  sample: string;
}

/**
 * A page for the human's browser session, not a product screen: it mounts, with fixture data, every library that
 * could be affected by a strict `Content-Security-Policy` (CodeMirror, ApexCharts, Radix's overlays) and lists any
 * policy violation the browser reports, live, on screen. Open it under `SecurityConfig::production_hardened()` and
 * read the list: empty means the libraries work under the policy. It is reachable only by typing its URL.
 */
export default function CspProbePage() {
  const [violations, setViolations] = useState<Violation[]>([]);
  const [code, setCode] = useState('{\n  "probe": true,\n  "note": "type here"\n}');
  const editorHost = useRef<HTMLDivElement>(null);
  const [styled, setStyled] = useState<boolean | null>(null);
  const theme = useChartTheme();

  useEffect(() => {
    const onViolation = (event: SecurityPolicyViolationEvent) =>
      setViolations((current) => [...current, { directive: event.violatedDirective, blocked: event.blockedURI || "(inline)", sample: event.sample }]);
    document.addEventListener("securitypolicyviolation", onViolation);
    return () => document.removeEventListener("securitypolicyviolation", onViolation);
  }, []);

  // CodeMirror's own stylesheet makes the scroller scrollable; without it the editor is an unstyled column of text.
  useEffect(() => {
    const id = window.setTimeout(() => {
      const scroller = editorHost.current?.querySelector(".cm-scroller");
      setStyled(scroller ? getComputedStyle(scroller).overflowX === "auto" : false);
    }, 500);
    return () => window.clearTimeout(id);
  }, []);

  const lineConfig = cartesian(
    "line",
    { kind: "line", x_type: "date", series: [{ name: "Fixture", points: [{ x: "2026-12-01", y: 4 }, { x: "2026-12-08", y: 9 }, { x: "2026-12-15", y: 6 }] }] },
    theme,
    180,
  );
  const donutConfig = donut({ kind: "donut", slices: [{ label: "A", value: 62 }, { label: "B", value: 38 }] }, theme, 180);

  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <h1 className="text-2xl font-semibold tracking-tight">Content Security Policy probe</h1>
        <p className="text-sm text-muted-foreground">
          Fixture data only. This page mounts the libraries a strict policy could break and lists every violation the browser reports.
        </p>
      </header>

      <section aria-labelledby="violations" className="rounded-lg border border-border p-4">
        <h2 id="violations" className="text-sm font-medium">
          Policy violations <span className="tabular-nums text-muted-foreground">{violations.length}</span>
        </h2>
        {violations.length === 0 ? (
          <p role="status" className="mt-2 text-sm text-muted-foreground">
            None reported so far. Open each control below, then check again.
          </p>
        ) : (
          <ul className="mt-2 space-y-1 font-mono text-xs">
            {violations.map((violation, index) => (
              <li key={index} className="rounded border border-destructive/30 bg-destructive/10 p-2 text-destructive">
                {violation.directive} blocked {violation.blocked} {violation.sample && `(${violation.sample})`}
              </li>
            ))}
          </ul>
        )}
      </section>

      <section aria-labelledby="codemirror" className="space-y-2 rounded-lg border border-border p-4">
        <h2 id="codemirror" className="text-sm font-medium">
          CodeMirror{" "}
          <span className="font-normal text-muted-foreground">
            {styled === null ? "checking its styles…" : styled ? "styled: its stylesheet applied" : "NOT styled: its stylesheet did not apply"}
          </span>
        </h2>
        <div ref={editorHost} className="overflow-hidden rounded-md border border-input">
          <CodeMirror value={code} height="140px" extensions={[json()]} onChange={setCode} />
        </div>
      </section>

      <section aria-labelledby="charts" className="space-y-2 rounded-lg border border-border p-4">
        <h2 id="charts" className="text-sm font-medium">
          ApexCharts
        </h2>
        <div className="grid gap-4 sm:grid-cols-2">
          <Suspense fallback={<p className="text-sm text-muted-foreground">Loading charts…</p>}>
            <ApexChart config={lineConfig} height={180} />
            <ApexChart config={donutConfig} height={180} />
          </Suspense>
        </div>
      </section>

      <section aria-labelledby="overlays" className="space-y-2 rounded-lg border border-border p-4">
        <h2 id="overlays" className="text-sm font-medium">
          Overlays (scroll lock, positioning)
        </h2>
        <div className="flex flex-wrap items-center gap-2">
          <Dialog>
            <DialogTrigger asChild>
              <Button variant="outline">Open dialog</Button>
            </DialogTrigger>
            <DialogContent>
              <DialogHeader>
                <DialogTitle>Dialog</DialogTitle>
                <DialogDescription>A modal locks the page behind it from scrolling.</DialogDescription>
              </DialogHeader>
            </DialogContent>
          </Dialog>
          <Popover>
            <PopoverTrigger asChild>
              <Button variant="outline">Open popover</Button>
            </PopoverTrigger>
            <PopoverContent>A popover, positioned by the library.</PopoverContent>
          </Popover>
          <Select>
            <SelectTrigger className="w-40">
              <SelectValue placeholder="Open select" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="a">Option A</SelectItem>
              <SelectItem value="b">Option B</SelectItem>
            </SelectContent>
          </Select>
          <Button variant="outline" onClick={() => toast.success("A toast, positioned by Sonner.")}>
            Show toast
          </Button>
        </div>
      </section>
    </div>
  );
}
