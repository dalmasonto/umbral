import { Icon } from "@/components/icon";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { DateTimeInput } from "@/features/records/fields/date-time-input";
import { FileDisplay } from "@/features/records/fields/displays";
import type { EditProps } from "@/features/records/fields/types";

const text = (value: EditProps["value"]) => (typeof value === "string" ? value : "");

export function TextEdit({ field, value, onChange, id, invalid, describedBy, disabled }: EditProps) {
  return (
    <Input
      id={id}
      value={text(value)}
      maxLength={field.max_length ?? undefined}
      disabled={disabled}
      aria-invalid={invalid || undefined}
      aria-describedby={describedBy}
      onChange={(event) => onChange(event.target.value)}
      className="h-9"
    />
  );
}

export function TextareaEdit({ field, value, onChange, id, invalid, describedBy, disabled }: EditProps) {
  return (
    <Textarea
      id={id}
      rows={5}
      value={text(value)}
      maxLength={field.max_length ?? undefined}
      disabled={disabled}
      aria-invalid={invalid || undefined}
      aria-describedby={describedBy}
      onChange={(event) => onChange(event.target.value)}
    />
  );
}

/** Code-like text: the same box, monospaced and never spell-checked. */
export function CodeEdit({ field, value, onChange, id, invalid, describedBy, disabled }: EditProps) {
  return (
    <Textarea
      id={id}
      rows={8}
      spellCheck={false}
      value={text(value)}
      maxLength={field.max_length ?? undefined}
      disabled={disabled}
      aria-invalid={invalid || undefined}
      aria-describedby={describedBy}
      onChange={(event) => onChange(event.target.value)}
      className="font-mono text-xs leading-5"
    />
  );
}

export function NumberEdit({ field, value, onChange, id, invalid, describedBy, disabled }: EditProps) {
  const whole = /int/i.test(field.type);
  return (
    <Input
      id={id}
      type="number"
      inputMode={whole ? "numeric" : "decimal"}
      step={whole ? 1 : "any"}
      value={text(value)}
      disabled={disabled}
      aria-invalid={invalid || undefined}
      aria-describedby={describedBy}
      onChange={(event) => onChange(event.target.value)}
      className="h-9 tabular-nums"
    />
  );
}

const UNSET = "__unset__";

/** A yes/no switch; a nullable boolean has a third answer ("not set"), so it is a three-way choice instead. */
export function BoolEdit({ field, value, onChange, id, describedBy, disabled }: EditProps) {
  if (field.nullable) {
    const current = value === true ? "yes" : value === false ? "no" : UNSET;
    return (
      <ToggleGroup
        id={id}
        type="single"
        variant="outline"
        size="sm"
        value={current}
        disabled={disabled}
        aria-describedby={describedBy}
        onValueChange={(next) => {
          // Radix reports "" when the pressed item is pressed again; keep the choice rather than clearing it.
          if (next === "") return;
          onChange(next === "yes" ? true : next === "no" ? false : null);
        }}
      >
        <ToggleGroupItem value="yes">Yes</ToggleGroupItem>
        <ToggleGroupItem value="no">No</ToggleGroupItem>
        <ToggleGroupItem value={UNSET}>Not set</ToggleGroupItem>
      </ToggleGroup>
    );
  }
  return (
    <div className="flex h-9 items-center gap-3">
      <Switch id={id} checked={value === true} disabled={disabled} aria-describedby={describedBy} onCheckedChange={onChange} />
      <span className="text-sm text-muted-foreground" aria-hidden="true">
        {value === true ? "Yes" : "No"}
      </span>
    </div>
  );
}

export function SelectEdit({ field, value, onChange, id, invalid, describedBy, disabled }: EditProps) {
  const current = text(value);
  return (
    <Select value={current === "" ? undefined : current} disabled={disabled} onValueChange={(next) => onChange(next === UNSET ? "" : next)}>
      <SelectTrigger id={id} aria-invalid={invalid || undefined} aria-describedby={describedBy} className="h-9 w-full">
        <SelectValue placeholder="Select…" />
      </SelectTrigger>
      <SelectContent>
        {field.nullable && <SelectItem value={UNSET}>None</SelectItem>}
        {field.choices.map((choice) => (
          <SelectItem key={String(choice.value)} value={String(choice.value)}>
            {choice.label}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

export function MultiSelectEdit({ field, value, onChange, id, describedBy, disabled }: EditProps) {
  const chosen = Array.isArray(value) ? (value as Array<string | number | boolean>).map(String) : [];
  return (
    <ToggleGroup
      id={id}
      type="multiple"
      variant="outline"
      size="sm"
      className="flex-wrap justify-start"
      value={chosen}
      disabled={disabled}
      aria-describedby={describedBy}
      onValueChange={(next) => onChange(field.choices.filter((choice) => next.includes(String(choice.value))).map((choice) => choice.value))}
    >
      {field.choices.map((choice) => (
        <ToggleGroupItem key={String(choice.value)} value={String(choice.value)}>
          {choice.label}
        </ToggleGroupItem>
      ))}
    </ToggleGroup>
  );
}

export function DateEdit({ field, value, onChange, id, invalid, describedBy, disabled }: EditProps) {
  return (
    <DateTimeInput
      id={id}
      value={text(value)}
      onChange={onChange}
      withTime={false}
      clearable={field.nullable}
      invalid={invalid}
      disabled={disabled}
      describedBy={describedBy}
      label={field.label}
    />
  );
}

export function DateTimeEdit({ field, value, onChange, id, invalid, describedBy, disabled }: EditProps) {
  return (
    <DateTimeInput
      id={id}
      value={text(value)}
      onChange={onChange}
      withTime
      clearable={field.nullable}
      invalid={invalid}
      disabled={disabled}
      describedBy={describedBy}
      label={field.label}
    />
  );
}

export function TimeEdit({ field, value, onChange, id, invalid, describedBy, disabled }: EditProps) {
  return (
    <Input
      id={id}
      type="time"
      step={1}
      value={text(value)}
      disabled={disabled}
      aria-invalid={invalid || undefined}
      aria-describedby={describedBy}
      aria-label={field.label}
      onChange={(event) => onChange(event.target.value)}
      className="h-9 w-40 tabular-nums"
    />
  );
}

/** A stored file or image: shown on the form, but changed by an upload, which the JSON record contract does not carry yet. */
export function StoredFileEdit() {
  return (
    <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
      <Icon name="lock" className="size-3" />
      Uploading a replacement is not available in this admin yet.
    </p>
  );
}

/** A stored file or image: shown as the card the record view uses, with the note that replacing it is not available here yet. */
export function FileEdit({ field, value }: EditProps) {
  return (
    <div className="space-y-2">
      <FileDisplay field={field} value={value} badges={undefined} />
      <StoredFileEdit />
    </div>
  );
}
