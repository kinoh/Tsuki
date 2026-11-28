export const testPassword = "test-browser-password";

export function authenticatedFetch(url: string, init: RequestInit = {}): Promise<Response> {
  const headers = new Headers(init.headers);
  headers.set("authorization", "Basic " + Buffer.from(`tsuki:${testPassword}`).toString("base64"));
  if (init.body) headers.set("content-type", "application/json");
  return fetch(url, { ...init, headers });
}
