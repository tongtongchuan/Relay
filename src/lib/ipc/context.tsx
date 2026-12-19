/* eslint-disable react-refresh/only-export-components */
import { createContext, useContext, type ReactNode } from "react";

import { ipc, type RelayIpc } from "./index";

const IpcContext = createContext<RelayIpc>(ipc);

export function IpcProvider({ value, children }: { value: RelayIpc; children: ReactNode }) {
  return <IpcContext.Provider value={value}>{children}</IpcContext.Provider>;
}

export function useIpc(): RelayIpc {
  return useContext(IpcContext);
}
