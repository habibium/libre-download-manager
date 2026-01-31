import { Settings } from "lucide-react";
import { motion } from "motion/react";
import { Link } from "wouter";
import { Button } from "@/components/ui/button";

export default function IndexPage() {
  return (
    <motion.div
      animate={{ opacity: 1 }}
      className="flex min-h-screen flex-col items-center justify-center bg-background p-4 text-foreground"
      exit={{ opacity: 0 }}
      initial={{ opacity: 0 }}
      transition={{ duration: 0.2 }}
    >
      <h1 className="mb-8 font-bold text-4xl">Libre Download Manager</h1>
      <Link href="/settings">
        <Button className="gap-2" variant="outline">
          <Settings className="h-4 w-4" />
          Settings
        </Button>
      </Link>
    </motion.div>
  );
}
