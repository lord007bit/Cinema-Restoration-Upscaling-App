// SPDX-FileCopyrightText: 2026 lord007bit
// SPDX-License-Identifier: GPL-3.0-or-later

import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// FilmSutra frontend build.
// - dev server binds 5173 (strict) for Tauri devUrl
// - src-tauri is watched by the Rust side, excluded here
// (Tauri CLI 2.x needs no vite plugin — beforeDevCommand/beforeBuildCommand
//  in tauri.conf.json drive it)
export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
});
