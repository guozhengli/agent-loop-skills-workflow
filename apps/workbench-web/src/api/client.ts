export interface HealthResponse {
  status: "ok";
  service: "workbench-api";
}

type FetchLike = (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>;

export const WORKBENCH_TOKEN_STORAGE_KEY = "workbench.write-token";

export function captureWorkbenchToken(
  location: Location = window.location,
  history: History = window.history,
  storage: Storage = window.sessionStorage
) {
  const url = new URL(location.href);
  const fragment = new URLSearchParams(url.hash.slice(1));
  const token = fragment.get("workbench_token");
  if (!token) {
    return;
  }

  storage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, token);
  fragment.delete("workbench_token");
  url.hash = fragment.size > 0 ? fragment.toString() : "";
  history.replaceState(history.state, "", `${url.pathname}${url.search}${url.hash}`);
}

export function workbenchFetch(
  input: RequestInfo | URL,
  init: RequestInit = {},
  fetcher: FetchLike = fetch
) {
  const method = (init.method ?? "GET").toUpperCase();
  if (["GET", "HEAD", "OPTIONS"].includes(method)) {
    return fetcher(input, init);
  }

  const token = window.sessionStorage.getItem(WORKBENCH_TOKEN_STORAGE_KEY);
  const headers = new Headers(init.headers);
  if (token) {
    headers.set("X-Workbench-Token", token);
  }
  return fetcher(input, { ...init, headers });
}

export async function fetchHealth(fetcher: FetchLike = fetch): Promise<HealthResponse> {
  const response = await fetcher("/api/health");

  if (!response.ok) {
    throw new Error(`Health check failed: ${response.status}`);
  }

  return response.json() as Promise<HealthResponse>;
}
