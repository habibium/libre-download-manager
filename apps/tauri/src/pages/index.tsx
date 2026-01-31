import {
  Add01Icon,
  ArrowDown01Icon,
  ArrowUp01Icon,
  Delete02Icon,
  FilterIcon,
  PauseIcon,
  PlayIcon,
  Search01Icon,
  Settings02Icon,
} from "@hugeicons/core-free-icons";
import { HugeiconsIcon } from "@hugeicons/react";
import { AnimatePresence, motion } from "motion/react";
import { useState } from "react";
import { Link } from "wouter";

import { type Download, DownloadItem } from "@/components/download-item";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";

// Mock data for downloads
const MOCK_DOWNLOADS: Download[] = [
  {
    id: "1",
    filename: "ubuntu-24.04-desktop-amd64.iso",
    url: "https://releases.ubuntu.com/24.04/ubuntu-24.04-desktop-amd64.iso",
    fileType: "other",
    downloadedBytes: 458_752_000,
    totalBytes: 5_200_000_000,
    downloadSpeed: 2_450_000,
    uploadSpeed: 31_000,
    elapsedTime: 187,
    remainingTime: 1932,
    status: "downloading",
    selected: true,
  },
  {
    id: "2",
    filename: "project-assets.zip",
    url: "https://cdn.example.com/downloads/project-assets.zip",
    fileType: "zip",
    downloadedBytes: 892_000_000,
    totalBytes: 1_340_000_000,
    downloadSpeed: 3_120_000,
    uploadSpeed: 45_000,
    elapsedTime: 286,
    remainingTime: 144,
    status: "downloading",
    selected: true,
  },
  {
    id: "3",
    filename: "vacation-photos-2024.zip",
    url: "https://photos.cloud.example/export/vacation-photos-2024.zip",
    fileType: "image",
    downloadedBytes: 2_100_000_000,
    totalBytes: 2_100_000_000,
    downloadSpeed: 0,
    uploadSpeed: 0,
    elapsedTime: 842,
    remainingTime: 0,
    status: "completed",
    selected: false,
  },
  {
    id: "4",
    filename: "clean-architecture-book.pdf",
    url: "https://books.example.com/ebooks/clean-architecture-book.pdf",
    fileType: "pdf",
    downloadedBytes: 12_400_000,
    totalBytes: 45_000_000,
    downloadSpeed: 0,
    uploadSpeed: 0,
    elapsedTime: 15,
    remainingTime: 0,
    status: "paused",
    selected: false,
  },
  {
    id: "5",
    filename: "node-v22.0.0.pkg",
    url: "https://nodejs.org/dist/v22.0.0/node-v22.0.0.pkg",
    fileType: "other",
    downloadedBytes: 0,
    totalBytes: 98_000_000,
    downloadSpeed: 0,
    uploadSpeed: 0,
    elapsedTime: 0,
    remainingTime: 0,
    status: "queued",
    selected: false,
  },
];

function formatBytes(bytes: number): string {
  if (bytes === 0) return "0 B";
  const k = 1024;
  const sizes = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return `${parseFloat((bytes / k ** i).toFixed(1))} ${sizes[i]}`;
}

function formatSpeed(bytesPerSecond: number): string {
  return `${formatBytes(bytesPerSecond)}/s`;
}

export default function IndexPage() {
  const [downloads, setDownloads] = useState<Download[]>(MOCK_DOWNLOADS);
  const [searchQuery, setSearchQuery] = useState("");
  const [filter, setFilter] = useState<"all" | "active" | "completed">("all");

  const selectedCount = downloads.filter((d) => d.selected).length;
  const allSelected =
    downloads.length > 0 && selectedCount === downloads.length;
  const someSelected = selectedCount > 0 && selectedCount < downloads.length;

  // Calculate total stats
  const activeDownloads = downloads.filter((d) => d.status === "downloading");
  const totalDownloadSpeed = activeDownloads.reduce(
    (acc, d) => acc + d.downloadSpeed,
    0,
  );
  const totalUploadSpeed = activeDownloads.reduce(
    (acc, d) => acc + d.uploadSpeed,
    0,
  );

  const filteredDownloads = downloads.filter((download) => {
    const matchesSearch =
      download.filename.toLowerCase().includes(searchQuery.toLowerCase()) ||
      download.url.toLowerCase().includes(searchQuery.toLowerCase());

    const matchesFilter =
      filter === "all" ||
      (filter === "active" &&
        (download.status === "downloading" || download.status === "paused")) ||
      (filter === "completed" && download.status === "completed");

    return matchesSearch && matchesFilter;
  });

  const handleSelectAll = (checked: boolean) => {
    setDownloads(downloads.map((d) => ({ ...d, selected: checked })));
  };

  const handleSelect = (id: string, selected: boolean) => {
    setDownloads(downloads.map((d) => (d.id === id ? { ...d, selected } : d)));
  };

  const handlePause = (id: string) => {
    setDownloads(
      downloads.map((d) =>
        d.id === id
          ? {
              ...d,
              status: "paused" as const,
              downloadSpeed: 0,
              uploadSpeed: 0,
            }
          : d,
      ),
    );
  };

  const handleResume = (id: string) => {
    setDownloads(
      downloads.map((d) =>
        d.id === id
          ? {
              ...d,
              status: "downloading" as const,
              downloadSpeed: 2_450_000,
              uploadSpeed: 31_000,
            }
          : d,
      ),
    );
  };

  const handleCancel = (id: string) => {
    setDownloads(downloads.filter((d) => d.id !== id));
  };

  return (
    <motion.div
      animate={{ opacity: 1 }}
      className="flex min-h-screen flex-col bg-background"
      exit={{ opacity: 0 }}
      initial={{ opacity: 0 }}
      transition={{ duration: 0.2 }}
    >
      {/* Header */}
      <header className="sticky top-0 z-10 border-border/50 border-b bg-background/80 backdrop-blur-xl">
        <div className="flex items-center gap-3 px-4 py-3">
          {/* Search */}
          <div className="relative max-w-md flex-1">
            <HugeiconsIcon
              className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"
              icon={Search01Icon}
              strokeWidth={2}
            />
            <Input
              className="h-9 pr-16 pl-9"
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="Search downloads..."
              value={searchQuery}
            />
            <kbd className="pointer-events-none absolute top-1/2 right-2.5 hidden -translate-y-1/2 select-none items-center gap-0.5 rounded border border-border bg-muted px-1.5 font-medium font-mono text-[10px] text-muted-foreground sm:flex">
              <span className="text-xs">⌘</span>K
            </kbd>
          </div>

          {/* Actions */}
          <div className="flex items-center gap-2">
            <Button className="gap-1.5" size="lg">
              <HugeiconsIcon
                data-icon="inline-start"
                icon={Add01Icon}
                strokeWidth={2}
              />
              Add
            </Button>
            <Link href="/settings">
              <Button size="icon-lg" variant="ghost">
                <HugeiconsIcon icon={Settings02Icon} strokeWidth={1.5} />
              </Button>
            </Link>
          </div>
        </div>

        {/* Toolbar */}
        <div className="flex items-center justify-between border-border/30 border-t px-4 py-2">
          <div className="flex items-center gap-4">
            <div className="flex items-center gap-2">
              <Checkbox
                checked={allSelected}
                data-indeterminate={someSelected}
                onCheckedChange={handleSelectAll}
              />
              <span className="text-muted-foreground text-xs">
                {selectedCount > 0 ? `${selectedCount} selected` : "Select all"}
              </span>
            </div>

            {selectedCount > 0 && (
              <motion.div
                animate={{ opacity: 1, x: 0 }}
                className="flex items-center gap-1"
                initial={{ opacity: 0, x: -10 }}
              >
                <Button size="sm" variant="ghost">
                  <HugeiconsIcon icon={PauseIcon} strokeWidth={2} />
                  Pause
                </Button>
                <Button size="sm" variant="ghost">
                  <HugeiconsIcon icon={PlayIcon} strokeWidth={2} />
                  Resume
                </Button>
                <Button size="sm" variant="destructive">
                  <HugeiconsIcon icon={Delete02Icon} strokeWidth={2} />
                  Remove
                </Button>
              </motion.div>
            )}
          </div>

          <div className="flex items-center gap-4">
            {/* Filter Pills */}
            <div className="flex items-center gap-1 rounded-lg border border-border/50 bg-muted/30 p-0.5">
              {(["all", "active", "completed"] as const).map((f) => (
                <button
                  className={cn(
                    "rounded-md px-2.5 py-1 font-medium text-xs transition-all",
                    filter === f
                      ? "bg-background text-foreground shadow-sm"
                      : "text-muted-foreground hover:text-foreground",
                  )}
                  key={f}
                  onClick={() => setFilter(f)}
                  type="button"
                >
                  {f.charAt(0).toUpperCase() + f.slice(1)}
                </button>
              ))}
            </div>

            {/* Stats Summary */}
            <div className="hidden items-center gap-4 text-xs sm:flex">
              <div className="flex items-center gap-1.5 text-primary">
                <HugeiconsIcon
                  className="size-3.5"
                  icon={ArrowDown01Icon}
                  strokeWidth={2}
                />
                <span className="font-medium font-mono">
                  {formatSpeed(totalDownloadSpeed)}
                </span>
              </div>
              <div className="flex items-center gap-1.5 text-muted-foreground">
                <HugeiconsIcon
                  className="size-3.5"
                  icon={ArrowUp01Icon}
                  strokeWidth={2}
                />
                <span className="font-mono">
                  {formatSpeed(totalUploadSpeed)}
                </span>
              </div>
            </div>
          </div>
        </div>
      </header>

      {/* Download List */}
      <main className="flex-1 overflow-auto p-4">
        <div className="mx-auto max-w-5xl space-y-3">
          <AnimatePresence mode="popLayout">
            {filteredDownloads.length > 0 ? (
              filteredDownloads.map((download) => (
                <DownloadItem
                  download={download}
                  key={download.id}
                  onCancel={handleCancel}
                  onPause={handlePause}
                  onResume={handleResume}
                  onSelect={handleSelect}
                />
              ))
            ) : (
              <motion.div
                animate={{ opacity: 1, scale: 1 }}
                className="flex flex-col items-center justify-center py-24 text-center"
                exit={{ opacity: 0, scale: 0.95 }}
                initial={{ opacity: 0, scale: 0.95 }}
              >
                <div className="mb-4 flex size-16 items-center justify-center rounded-2xl bg-muted/50">
                  <HugeiconsIcon
                    className="size-8 text-muted-foreground"
                    icon={FilterIcon}
                    strokeWidth={1.5}
                  />
                </div>
                <h3 className="mb-1 font-medium text-foreground text-sm">
                  No downloads found
                </h3>
                <p className="text-muted-foreground text-xs">
                  {searchQuery
                    ? "Try adjusting your search query"
                    : "Add a new download to get started"}
                </p>
              </motion.div>
            )}
          </AnimatePresence>
        </div>
      </main>

      {/* Status Bar */}
      <footer className="border-border/50 border-t bg-card/50 px-4 py-2 backdrop-blur-sm">
        <div className="mx-auto flex max-w-5xl items-center justify-between text-[11px] text-muted-foreground">
          <span>
            {activeDownloads.length} active ·{" "}
            {downloads.filter((d) => d.status === "completed").length} completed
            · {downloads.filter((d) => d.status === "queued").length} queued
          </span>
          <span className="font-mono">Libre Download Manager v0.1.0</span>
        </div>
      </footer>
    </motion.div>
  );
}
