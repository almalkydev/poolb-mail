import React, { createContext, useContext } from "react";
import type { SettingsContextValue } from "./types";

const SettingsContext = createContext<SettingsContextValue | null>(null);

export const SettingsProvider: React.FC<{
  value: SettingsContextValue;
  children: React.ReactNode;
}> = ({ value, children }) => (
  <SettingsContext.Provider value={value}>{children}</SettingsContext.Provider>
);

export function useSettingsCtx(): SettingsContextValue {
  const ctx = useContext(SettingsContext);
  if (!ctx) {
    throw new Error("useSettingsCtx must be used inside <SettingsProvider>");
  }
  return ctx;
}
