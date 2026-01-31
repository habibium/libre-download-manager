import {
  ArrowDown01Icon,
  ArrowUp01Icon,
  Cancel01Icon,
  File01Icon,
  FileZipIcon,
  Image01Icon,
  MoreHorizontalIcon,
  PauseIcon,
  Pdf01Icon,
  PlayIcon,
} from "@hugeicons/core-free-icons";
import { HugeiconsIcon } from "@hugeicons/react";
import { motion } from "motion/react";

import { Checkbox } from "@/components/ui/checkbox";
import { Progress } from "@/components/ui/progress";
import { cn } from "@/lib/utils";

export type DownloadStatus =
  | "downloading"
  | "paused"
  | "completed"
  | "queued"
  | "error";

export interface Download {
  id: string;
  filename: string;
  url: string;
  fileType: "zip" | "image" | "pdf" | "video" | "audio" | "other";
  downloadedBytes: number;
  totalBytes: number;
  downloadSpeed: number;
  uploadSpeed: number;
  elapsedTime: number;
  remainingTime: number;
  status: DownloadStatus;
  selected?: boolean;
}

interface DownloadItemProps {
  download: Download;
  onSelect?: (id: string, selected: boolean) => void;
  onPause?: (id: string) => void;
  onResume?: (id: string) => void;
  onCancel?: (id: string) => void;
  className?: string;
}

const FILE_ICONS = {
  zip: FileZipIcon,
  image: Image01Icon,
  pdf: Pdf01Icon,
  video: File01Icon,
  audio: File01Icon,
  other: File01Icon,
};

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

function formatTime(seconds: number): string {
  if (seconds < 60) return `${seconds}s`;
  if (seconds < 3600) {
    const mins = Math.floor(seconds / 60);
    const secs = seconds % 60;
    return `${mins}:${secs.toString().padStart(2, "0")}`;
  }
  const hours = Math.floor(seconds / 3600);
  const mins = Math.floor((seconds % 3600) / 60);
  const secs = seconds % 60;
  return `${hours}:${mins.toString().padStart(2, "0")}:${secs.toString().padStart(2, "0")}`;
}

export function DownloadItem({
  download,
  onSelect,
  onPause,
  onResume,
  onCancel,
  className,
}: DownloadItemProps) {
  const {
    id,
    filename,
    url,
    fileType,
    downloadedBytes,
    totalBytes,
    downloadSpeed,
    uploadSpeed,
    elapsedTime,
    remainingTime,
    status,
    selected,
  } = download;

  const progress = totalBytes > 0 ? (downloadedBytes / totalBytes) * 100 : 0;
  const FileIcon = FILE_ICONS[fileType] || FILE_ICONS.other;
  const isActive = status === "downloading";

  return (
    <motion.div
      animate={{ opacity: 1, y: 0 }}
      className={cn(
        "group relative overflow-hidden rounded-xl border border-border/60 bg-card/50 backdrop-blur-sm transition-all duration-200",
        "hover:border-primary/30 hover:bg-card/80 hover:shadow-lg hover:shadow-primary/5",
        selected && "border-primary/50 bg-primary/5",
        className,
      )}
      exit={{ opacity: 0, y: -10 }}
      initial={{ opacity: 0, y: 10 }}
      layout
      transition={{ duration: 0.2 }}
    >
      {/* Subtle gradient overlay */}
      <div className="pointer-events-none absolute inset-0 bg-linear-to-r from-primary/2 via-transparent to-transparent" />

      <div className="relative flex items-center gap-4 p-4">
        {/* Checkbox */}
        <div className="flex items-center">
          <Checkbox
            checked={selected}
            onCheckedChange={(checked) => onSelect?.(id, checked as boolean)}
          />
        </div>

        {/* File Icon */}
        <div
          className={cn(
            "flex size-12 shrink-0 items-center justify-center rounded-lg border border-border/50 bg-muted/30",
            fileType === "zip" && "text-amber-500",
            fileType === "image" && "text-emerald-500",
            fileType === "pdf" && "text-rose-500",
            fileType === "video" && "text-violet-500",
            fileType === "audio" && "text-cyan-500",
          )}
        >
          <HugeiconsIcon className="size-6" icon={FileIcon} strokeWidth={1.5} />
        </div>

        {/* File Info */}
        <div className="min-w-0 flex-1">
          <div className="flex items-center justify-between gap-4">
            <div className="min-w-0 flex-1">
              <h3 className="truncate font-medium text-foreground text-sm">
                {filename}
              </h3>
              <p className="mt-0.5 truncate text-muted-foreground text-xs">
                {url}
              </p>
            </div>

            {/* Stats */}
            <div className="hidden shrink-0 items-center gap-6 text-right sm:flex">
              <div className="space-y-0.5">
                <p className="text-[11px] text-muted-foreground">
                  Elapsed {formatTime(elapsedTime)}
                </p>
                <p className="text-[11px] text-muted-foreground">
                  Remaining {formatTime(remainingTime)}
                </p>
              </div>
              <div className="space-y-0.5 text-right">
                <div className="flex items-center justify-end gap-1.5 text-sm">
                  <HugeiconsIcon
                    className="size-3 text-primary"
                    icon={ArrowDown01Icon}
                    strokeWidth={2}
                  />
                  <span className="font-medium font-mono text-foreground">
                    {formatSpeed(downloadSpeed)}
                  </span>
                </div>
                <div className="flex items-center justify-end gap-1.5 text-xs">
                  <HugeiconsIcon
                    className="size-3 text-muted-foreground"
                    icon={ArrowUp01Icon}
                    strokeWidth={2}
                  />
                  <span className="font-mono text-muted-foreground">
                    {formatSpeed(uploadSpeed)}
                  </span>
                </div>
              </div>
            </div>

            {/* Actions */}
            <div className="flex shrink-0 items-center gap-1 opacity-0 transition-opacity group-hover:opacity-100">
              {isActive ? (
                <button
                  className="rounded-lg p-1.5 text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
                  onClick={() => onPause?.(id)}
                  type="button"
                >
                  <HugeiconsIcon
                    className="size-4"
                    icon={PauseIcon}
                    strokeWidth={2}
                  />
                </button>
              ) : status === "paused" ? (
                <button
                  className="rounded-lg p-1.5 text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
                  onClick={() => onResume?.(id)}
                  type="button"
                >
                  <HugeiconsIcon
                    className="size-4"
                    icon={PlayIcon}
                    strokeWidth={2}
                  />
                </button>
              ) : null}
              <button
                className="rounded-lg p-1.5 text-muted-foreground transition-colors hover:bg-destructive/10 hover:text-destructive"
                onClick={() => onCancel?.(id)}
                type="button"
              >
                <HugeiconsIcon
                  className="size-4"
                  icon={Cancel01Icon}
                  strokeWidth={2}
                />
              </button>
              <button
                className="rounded-lg p-1.5 text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
                type="button"
              >
                <HugeiconsIcon
                  className="size-4"
                  icon={MoreHorizontalIcon}
                  strokeWidth={2}
                />
              </button>
            </div>
          </div>

          {/* Progress Section */}
          <div className="mt-3 space-y-1.5">
            <div className="flex items-center gap-3">
              <Progress className="flex-1" value={progress} />
              <span className="shrink-0 font-mono text-muted-foreground text-xs">
                {progress.toFixed(1)}%
              </span>
            </div>
            <div className="flex items-center justify-between text-[11px]">
              <span className="text-muted-foreground">
                {formatBytes(downloadedBytes)} / {formatBytes(totalBytes)}
              </span>
              {status === "paused" && (
                <span className="font-medium text-amber-500">Paused</span>
              )}
              {status === "error" && (
                <span className="font-medium text-destructive">Error</span>
              )}
              {status === "queued" && (
                <span className="text-muted-foreground">Queued</span>
              )}
            </div>
          </div>
        </div>
      </div>
    </motion.div>
  );
}
