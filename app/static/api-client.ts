export class ApiError extends Error {
  status: number;
  constructor(status: number, detail?: string) {
    super(detail || `HTTP ${status}`);
    this.name = 'ApiError';
    this.status = status;
  }
}

export function createJsonClient({ fetchImpl = globalThis.fetch, onSuccess = () => {}, onError = () => {} }: {
  fetchImpl?: typeof fetch;
  onSuccess?: (url: string, options: RequestInit) => void;
  onError?: (error: Error, url: string, options: RequestInit) => void;
} = {}) {
  return async function fetchJson(url: string, options: RequestInit = {}): Promise<unknown> {
    try {
      const response = await fetchImpl(url, options);
      if (!response.ok) {
        let detail;
        try {
          const body: unknown = await response.json();
          if (typeof body === 'object' && body !== null && 'detail' in body && typeof body.detail === 'string') detail = body.detail;
        } catch { /* Proxies can return non-JSON error pages. */ }
        throw new ApiError(response.status, detail);
      }
      const data: unknown = await response.json();
      onSuccess(url, options);
      return data;
    } catch (error) {
      onError(error instanceof Error ? error : new Error(String(error)), url, options);
      throw error;
    }
  };
}
