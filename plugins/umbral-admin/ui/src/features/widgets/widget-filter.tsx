import { useState } from "react";
import type { DateRange } from "react-day-picker";
import { Icon } from "@/components/icon";
import { Button } from "@/components/ui/button";
import { Calendar } from "@/components/ui/calendar";
import { Input } from "@/components/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import type { WidgetFilterSpec } from "@/lib/api-types";
import { cn } from "@/lib/utils";
import {
  DATE_PRESETS,
  DATETIME_PRESETS,
  describeRange,
  fromDay,
  rangeIsValid,
  toDay,
  toOffsetIso,
  zoneLabel,
  type FilterState,
  type RangePreset,
} from "@/features/widgets/widget-filters";

interface Props {
  spec: WidgetFilterSpec;
  state: FilterState;
  onChange: (next: FilterState) => void;
  /** The server refused this filter's value: the control is drawn as refused (destructive tone, an icon). */
  refused?: boolean;
}

const pad = (n: number) => String(n).padStart(2, "0");
const timeOf = (date: Date | undefined, fallback: string) => (date ? `${pad(date.getHours())}:${pad(date.getMinutes())}` : fallback);
const withTime = (day: Date, time: string): Date => {
  const [hours = "0", minutes = "0"] = time.split(":");
  return new Date(day.getFullYear(), day.getMonth(), day.getDate(), Number(hours), Number(minutes));
};

/**
 * A date range, or a date range with times, in a popover: pick the days on a calendar (future days are off), set
 * the times in the viewer's zone (stated), or take a preset, then Apply. Apply stays off until the end is after the
 * start, so a backwards range can never be sent.
 */
function RangeFilter({ spec, state, onChange, refused = false }: Props & { spec: Extract<WidgetFilterSpec, { kind: "date_range" | "datetime_range" }> }) {
  const withTimes = spec.kind === "datetime_range";
  const [open, setOpen] = useState(false);
  const current = {
    start: state.start ? (withTimes ? new Date(state.start) : fromDay(state.start)) : undefined,
    end: state.end ? (withTimes ? new Date(state.end) : fromDay(state.end)) : undefined,
  };
  const [range, setRange] = useState<DateRange | undefined>();
  const [startTime, setStartTime] = useState("00:00");
  const [endTime, setEndTime] = useState("23:59");

  const begin = (next: boolean) => {
    if (next) {
      setRange(current.start ? { from: current.start, to: current.end } : undefined);
      setStartTime(timeOf(current.start, "00:00"));
      setEndTime(timeOf(current.end, "23:59"));
    }
    setOpen(next);
  };

  const from = range?.from;
  const to = range?.to ?? range?.from;
  const startAt = from ? (withTimes ? withTime(from, startTime) : from) : undefined;
  const endAt = to ? (withTimes ? withTime(to, endTime) : to) : undefined;
  // A date range may be one day (both ends the same); a time range must move forward.
  const valid = withTimes ? rangeIsValid(startAt, endAt) : !!startAt && !!endAt && endAt >= startAt;

  const usePreset = (preset: RangePreset) => {
    const { start, end } = preset.range(new Date());
    setRange({ from: new Date(start.getFullYear(), start.getMonth(), start.getDate()), to: new Date(end.getFullYear(), end.getMonth(), end.getDate()) });
    setStartTime(timeOf(start, "00:00"));
    setEndTime(timeOf(end, "23:59"));
  };

  return (
    <Popover open={open} onOpenChange={begin}>
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="outline"
          size="sm"
          aria-label={spec.label}
          className={cn("h-8 gap-1.5 px-2.5 font-normal tabular-nums", refused && "border-destructive/30 bg-destructive/10 text-destructive hover:bg-destructive/15 hover:text-destructive")}
        >
          <Icon name={refused ? "circle-alert" : withTimes ? "calendar-clock" : "calendar"} className={cn("size-3.5", !refused && "text-muted-foreground")} />
          {/* With no window in force the control says what it is, not a stale range. */}
          {describeRange(spec.kind, state, spec.label)}
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="w-auto p-0">
        <div className="flex flex-col gap-4 p-3 sm:flex-row">
          <Calendar mode="range" selected={range} onSelect={setRange} disabled={{ after: new Date() }} defaultMonth={from} className="p-0" />
          <div className="w-64 space-y-3 sm:border-l sm:border-border sm:pl-4">
            {withTimes && (
              <>
                <TimeRow label="Start" day={from} time={startTime} onTime={setStartTime} />
                <TimeRow label="End" day={to} time={endTime} onTime={setEndTime} />
                <p className="text-xs text-muted-foreground">Times are in {zoneLabel()}.</p>
              </>
            )}
            <div className="flex flex-wrap gap-1.5">
              {(withTimes ? DATETIME_PRESETS : DATE_PRESETS).map((preset) => (
                <Button key={preset.label} type="button" variant="outline" size="sm" className="h-7 px-2 text-xs" onClick={() => usePreset(preset)}>
                  {preset.label}
                </Button>
              ))}
            </div>
            {withTimes && from && !valid && <p role="alert" className="text-xs text-destructive">The end must be after the start.</p>}
          </div>
        </div>
        <div className="flex items-center justify-between border-t border-border p-2">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={() => {
              onChange({});
              setOpen(false);
            }}
          >
            Clear
          </Button>
          <span className="flex gap-2">
            <Button type="button" variant="outline" size="sm" onClick={() => setOpen(false)}>
              Cancel
            </Button>
            <Button
              type="button"
              size="sm"
              disabled={!valid}
              onClick={() => {
                if (!startAt || !endAt) return;
                onChange(withTimes ? { start: toOffsetIso(startAt), end: toOffsetIso(endAt) } : { start: toDay(startAt), end: toDay(endAt) });
                setOpen(false);
              }}
            >
              Apply
            </Button>
          </span>
        </div>
      </PopoverContent>
    </Popover>
  );
}

function TimeRow({ label, day, time, onTime }: { label: string; day: Date | undefined; time: string; onTime: (value: string) => void }) {
  return (
    <div className="space-y-1.5">
      <div className="text-xs font-medium">{label}</div>
      <div className="flex gap-2">
        <span className="flex h-8 min-w-0 flex-1 items-center rounded-md border border-input bg-background px-2 text-sm tabular-nums text-muted-foreground">
          {day ? new Intl.DateTimeFormat(undefined, { dateStyle: "medium" }).format(day) : "Pick a day"}
        </span>
        <Input type="time" value={time} aria-label={`${label} time`} onChange={(event) => onTime(event.target.value)} className="h-8 w-32 shrink-0 px-2 tabular-nums" />
      </div>
    </div>
  );
}

/** One control per filter kind: a segmented control for a period, a select for a choice, a popover for a range. */
export function WidgetFilter({ spec, state, onChange, refused }: Props) {
  if (spec.kind === "period") {
    return (
      <ToggleGroup
        type="single"
        variant="outline"
        size="sm"
        aria-label={spec.label}
        value={state.value ?? ""}
        onValueChange={(value) => value && onChange({ value })}
      >
        {spec.presets.map((preset) => (
          <ToggleGroupItem key={preset.value} value={preset.value} className="tabular-nums">
            {preset.label}
          </ToggleGroupItem>
        ))}
      </ToggleGroup>
    );
  }
  if (spec.kind === "choice") {
    return (
      <Select value={state.value ?? ""} onValueChange={(value) => onChange({ value })}>
        <SelectTrigger size="sm" aria-label={spec.label} className="h-8 gap-1.5">
          <span className="text-muted-foreground">{spec.label}</span>
          <SelectValue placeholder="Any" />
        </SelectTrigger>
        <SelectContent align="end">
          {spec.options.map((option) => (
            <SelectItem key={option.value} value={option.value}>
              {option.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    );
  }
  return <RangeFilter spec={spec} state={state} onChange={onChange} refused={refused === true} />;
}
