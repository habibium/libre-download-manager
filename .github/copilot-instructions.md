# AI Coding Agent Instructions for Libre Download Manager

## Project Architecture & Tech Stack

- **Monorepo Structure**: Uses Bun workspaces. Main app resides in `apps/tauri`.  
- **Frontend**: React 19 + Vite + Tailwind CSS v4.  
  - **Routing**: `wouter` for lightweight routing.  
  - **State Management**: `zustand` for global state.  
  - **Animation**: `motion` and `tw-animate-css`.  
  - **UI Library**: Shadcn components, `@base-ui/react`, `@hugeicons/react` for icons. Install components like this `bunx --bun shadcn@latest add accordion`.
- **Backend (Tauri)**: Rust-based Tauri v2 application in `apps/tauri/src-tauri`.  
  - **Tray Integration**: Custom system tray implementation in `lib.rs` managing app visibility and quick actions.  

## Critical Workflows

- **Package Manager**: **ALWAYS** use `bun`. Never use `npm`, `yarn`, or `pnpm`.  
- **Development**:
  - Run app: `bun run dev` (from root) or `bun --filter 'ldm-tauri' tauri dev`.
- **Linting & Formatting**:
  - **Tool**: `biome` (configured in `biome.json`).  
  - Check: `bun run check`.  
  - Format: `bun run format`.  
  - Lint: `bun run lint`.  

## Code Styles & Conventions

- **Styling**: Tailwind CSS v4. Use `@apply` sparingly. Prefer utility classes.  
  - Configuration: `@tailwindcss/vite` plugin in `vite.config.ts`.  
- **Component Imports**: `import { Button } from "@/components/ui/button"` (via `tsconfig` paths).  
- **Class Merging**: Use `cn()` utility (`clsx` + `tailwind-merge`) for conditional classes.  
  - *Example*: `className={cn("text-sm font-medium", className)}`  
- **Tauri Events**: Use `emit` / `listen` pattern for Rust <-> Frontend communication.  
  - *Example*: Rust `window.emit("tray-add-download", ())` -> Frontend listener.  

## Implementation Details to Note

- **System Tray**: Handled in `apps/tauri/src-tauri/src/lib.rs`.  
  - Menu actions: `show_hide`, `add_download`, `settings`, `quit`.  
- **Frontend Entry**: `apps/tauri/src/main.tsx` sets up providers and theme.  
- **Icons**: Use `@hugeicons/react` or `@hugeicons/core-free-icons`.  
- **File Structure**:
  - `components/ui/`: Reusable UI components.  
  - `pages/`: Route components.  
  - `src-tauri/capabilities/`: Tauri security and capability configuration.  

## Common Tasks

- **Adding a Dependency**: `cd apps/tauri && bun add <package>`.  
- **New UI Component**: Create in `apps/tauri/src/components/ui/` following Shadcn patterns.  
- **Rust Command**: Define in `src-tauri/src/lib.rs`, register in `tauri.conf.json`.  
