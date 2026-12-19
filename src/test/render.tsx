import type { ReactElement, ReactNode } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, type RenderOptions } from "@testing-library/react";
import { vi } from "vitest";

import { IpcProvider } from "../lib/ipc/context";
import type { RelayIpc } from "../lib/ipc";
import { createMockIpc } from "./mockIpc";

export function createTestQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        staleTime: 0,
      },
      mutations: {
        retry: false,
      },
    },
  });
}

export function createProviders(ipc: RelayIpc = createMockIpc()) {
  const queryClient = createTestQueryClient();
  return function Wrapper({ children }: { children: ReactNode }) {
    return (
      <IpcProvider value={ipc}>
        <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
      </IpcProvider>
    );
  };
}

export function renderWithProviders(
  ui: ReactElement,
  options: RenderOptions & { ipc?: RelayIpc } = {},
) {
  const { ipc: providedIpc, ...renderOptions } = options;
  const ipc = providedIpc ?? createMockIpc();
  const Wrapper = createProviders(ipc);
  return {
    ipc,
    ...render(ui, { wrapper: Wrapper, ...renderOptions }),
  };
}

export function mockFn<T extends (...args: never[]) => unknown>(fn: T) {
  return vi.mocked(fn);
}
