import { store } from "./skins";

export type UiSize = "standard" | "compact";
export type UiSizeTarget = "tools" | "panels";
export const COMPACT_TOOL_TRIM = 6;

const key = (target: UiSizeTarget) => `sketchcraft.uiSize.${target}`;

export const readUiSize = (value: string | null): UiSize => value === "compact" ? "compact" : "standard";
export const loadUiSize = (target: UiSizeTarget): UiSize => readUiSize(store.get(key(target)));
export const saveUiSize = (target: UiSizeTarget, size: UiSize) => store.set(key(target), size);
