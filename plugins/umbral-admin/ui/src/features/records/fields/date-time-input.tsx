import { useState } from "react";
import { Icon } from "@/components/icon";
import { Button } from "@/components/ui/button";
import { Calendar } from "@/components/ui/calendar";
import { Input } from "@/components/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { cn } from "@/lib/utils";

/** `2026-12-19` and `09:12` out of `2026-12-19T09:12` (or of a date alone). */
export function splitDateTime(value: string): { date: string; time: string } {
  const [date = "", time = ""] = value.split("T");
  return { date, time: time.slice(0, 5) };
}

function dayOf(date: string): Date | undefined {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  if (!match) return undefined;
  const day = new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]));
  return Number.isNaN(day.getTime()) ? undefined : day;
}

const pad = (n: number) => String(n).padStart(2, "0");
const isoDay = (day: Date) => `${day.getFullYear()}-${pad(day.getMonth() + 1)}-${pad(day.getDate())}`;

interface Props {
  id: string;
  /** `YYYY-MM-DD`, or `YYYY-MM-DDTHH:mm` when `withTime`; "" for nothing chosen. */
  value: string;
  onChange: (value: string) => void;
  withTime: boolean;
  /** An empty value is allowed, so the chosen day can be cleared. */
  clearable: boolean;
  invalid: boolean;
  disabled: boolean;
  describedBy: string | undefined;
  /** What the control is for, for its accessible name ("Joined at, time"). */
  label: string;
}

/**
 * A day chosen from a calendar and, for a datetime, a time typed beside it: the shape the design draws. The value
 * is the string `<input type="datetime-local">` speaks, so it goes through the same codecs as any other field.
 */
export function DateTimeInput({ id, value, onChange, withTime, clearable, invalid, disabled, describedBy, label }: Props) {
  const [open, setOpen] = useState(false);
  const { date, time } = splitDateTime(value);
  const day = dayOf(date);
  const shown = day ? new Intl.DateTimeFormat(undefined, { dateStyle: "medium" }).format(day) : null;
  const join = (nextDate: string, nextTime: string) => (withTime && nextDate ? `${nextDate}T${nextTime || "00:00"}` : nextDate);

  return (
    <div className="flex gap-2">
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverTrigger asChild>
          <Button
            id={id}
            type="button"
            variant="outline"
            disabled={disabled}
            aria-invalid={invalid || undefined}
            aria-describedby={describedBy}
            className={cn("h-9 min-w-0 flex-1 justify-start gap-2 px-3 font-normal tabular-nums", !shown && "text-muted-foreground")}
          >
            <Icon name="calendar" className="size-3.5 shrink-0 text-muted-foreground" />
            <span className="truncate">{shown ?? "Pick a date"}</span>
          </Button>
        </PopoverTrigger>
        <PopoverContent className="w-auto p-0" align="start">
          <Calendar
            mode="single"
            selected={day}
            defaultMonth={day}
            onSelect={(picked) => {
              onChange(picked ? join(isoDay(picked), time) : "");
              setOpen(false);
            }}
          />
        </PopoverContent>
      </Popover>
      {withTime && (
        <Input
          type="time"
          value={time}
          disabled={disabled || !day}
          aria-label={`${label}, time`}
          title={day ? undefined : "Pick a date first"}
          onChange={(event) => onChange(join(date, event.target.value))}
          className="h-9 w-28 px-2 tabular-nums"
        />
      )}
      {clearable && value !== "" && (
        <Button type="button" variant="ghost" size="icon" className="size-9 shrink-0" disabled={disabled} aria-label={`Clear ${label}`} onClick={() => onChange("")}>
          <Icon name="x" className="size-3.5" />
        </Button>
      )}
    </div>
  );
}
