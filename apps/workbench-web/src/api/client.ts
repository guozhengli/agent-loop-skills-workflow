export interface HealthResponse {
  status: "ok";
  service: "workbench-api";
}

type FetchLike = (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>;

export async function fetchHealth(fetcher: FetchLike = fetch): Promise<HealthResponse> {
  const response = await fetcher("/api/health");

  if (!response.ok) {
    throw new Error(`Health check failed: ${response.status}`);
  }

  return response.json() as Promise<HealthResponse>;
}
