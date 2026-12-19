import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";

import App from "./App";
import { IpcProvider } from "./lib/ipc/context";
import { ipc } from "./lib/ipc";
import "./styles.css";

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      retry: 1,
      refetchOnWindowFocus: false,
    },
  },
});

const root = document.getElementById("root");
if (!root) throw new Error("Relay root element is missing");

createRoot(root).render(
  <StrictMode>
    <IpcProvider value={ipc}>
      <QueryClientProvider client={queryClient}>
        <App />
      </QueryClientProvider>
    </IpcProvider>
  </StrictMode>,
);
