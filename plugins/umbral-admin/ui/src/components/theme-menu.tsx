import { useChooseTheme } from "@/app/prefs";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Icon } from "@/components/icon";
import { isThemeChoice } from "@/lib/theme";
import { useTheme } from "@/lib/theme-provider";

/** Light, Dark or System. Shown on the login screen and in the app's top bar. */
export function ThemeMenu() {
  const { theme, appearance, choices } = useTheme();
  const choose = useChooseTheme();
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="outline" size="icon" aria-label="Change theme" title="Change theme">
          <Icon name={appearance === "dark" ? "moon" : "sun"} className="size-4" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-40">
        <DropdownMenuRadioGroup
          value={theme}
          onValueChange={(value) => {
            if (isThemeChoice(value)) choose(value);
          }}
        >
          {choices.map((choice) => (
            <DropdownMenuRadioItem key={choice.value} value={choice.value}>
              <Icon name={choice.icon} className="size-4 text-muted-foreground" />
              {choice.label}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
