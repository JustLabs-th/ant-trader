import type { MouseEvent } from 'react';
import { isTauri } from '@tauri-apps/api/core';

// A desktop webview does not open target="_blank" links, and Ant Trader has
// no opener plugin, so links in answers only open in the browser preview.
export function openExternally(event: MouseEvent<HTMLAnchorElement>, _url: string) {
  if (isTauri()) event.preventDefault();
}
