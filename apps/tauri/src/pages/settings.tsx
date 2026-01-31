import { XCircle } from "@hugeicons/core-free-icons";
import { HugeiconsIcon } from "@hugeicons/react";
import { motion } from "motion/react";
import { Link } from "wouter";
import { ThemeSwitcher } from "@/components/theme-switcher";
import { Button } from "@/components/ui/button";

export default function SettingsPage() {
  return (
    <motion.div
      animate={{ opacity: 1 }}
      className="fixed inset-0 z-50 flex flex-col bg-background/95 p-8 text-foreground backdrop-blur-sm"
      exit={{ opacity: 0 }}
      initial={{ opacity: 0 }}
      transition={{ duration: 0.2 }}
    >
      <div className="mb-8 flex items-center justify-between">
        <h2 className="font-bold text-2xl">Settings</h2>
        <Link href="/">
          <Button size="icon" variant="ghost">
            <HugeiconsIcon className="size-8" icon={XCircle} />
          </Button>
        </Link>
      </div>

      <div className="flex flex-col gap-4">
        <div className="flex flex-col gap-2">
          <h3 className="font-medium text-muted-foreground text-sm">
            Appearance
          </h3>
          <ThemeSwitcher />
        </div>
      </div>
    </motion.div>
  );
}
