export const WINDOW_INVENTORY_ARG = "--pond-window-inventory";

export interface WindowInventoryEvent {
  /** Milliseconds after the preload context started. */
  at: number;
  type: "query" | "method";
  name: string;
}
