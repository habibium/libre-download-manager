import { Monitor, Moon, Sun } from "@hugeicons/core-free-icons";
import { HugeiconsIcon } from "@hugeicons/react";
import { useTheme } from "next-themes";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export function ThemeSwitcher() {
  const { theme, setTheme } = useTheme();

  return (
    <div className="flex items-center gap-2 self-start rounded-lg border bg-background/50 p-1 backdrop-blur-sm">
      <Button
        className={cn(
          "h-8 w-8 rounded-md px-0 transition-all",
          theme === "light" && "bg-accent text-accent-foreground shadow-sm",
        )}
        onClick={() => setTheme("light")}
        size="sm"
        title="Light Mode"
        variant="ghost"
      >
        <HugeiconsIcon className="size-4" icon={Sun} />
        <span className="sr-only">Light</span>
      </Button>
      <Button
        className={cn(
          "h-8 w-8 rounded-md px-0 transition-all",
          theme === "dark" && "bg-accent text-accent-foreground shadow-sm",
        )}
        onClick={() => setTheme("dark")}
        size="sm"
        title="Dark Mode"
        variant="ghost"
      >
        <HugeiconsIcon className="size-4" icon={Moon} />
        <span className="sr-only">Dark</span>
      </Button>
      <Button
        className={cn(
          "h-8 w-8 rounded-md px-0 transition-all",
          theme === "system" && "bg-accent text-accent-foreground shadow-sm",
        )}
        onClick={() => setTheme("system")}
        size="sm"
        title="System Mode"
        variant="ghost"
      >
        <HugeiconsIcon className="size-4" icon={Monitor} />
        <span className="sr-only">System</span>
      </Button>
    </div>
  );
}
