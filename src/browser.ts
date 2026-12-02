import { lookup } from "node:dns/promises";
import { get } from "node:https";
import { isIP } from "node:net";
import ipaddr from "ipaddr.js";
import { chromium } from "playwright-core";

export type BrowserReading = {
  url: string;
  title: string;
  text: string;
  truncated: boolean;
  links: { text: string; url: string }[];
};

export function pageUrl(input: string): URL {
  const url = new URL(input);
  if (url.protocol !== "https:" || url.username || url.password || url.port) {
    throw new Error("browser requires a public HTTPS URL on port 443 without credentials");
  }
  return url;
}

export function publicAddress(address: string): boolean {
  const ip = ipaddr.parse(address);
  if (ip.range() !== "unicast") return false;
  return ip.kind() === "ipv4" || (ip.toByteArray()[0] & 0xe0) === 0x20;
}

type Document = { url: string; contentType: string; body: Buffer };

// Pin the connection to the address we checked, including after each redirect.
// Chromium receives only the resulting document, without access to the server's network.
async function loadDocument(input: string, signal: AbortSignal): Promise<Document> {
  let url = pageUrl(input);
  for (let redirects = 0; redirects <= 8; redirects++) {
    signal.throwIfAborted();
    const host = url.hostname.replace(/^\[|\]$/g, "");
    const addresses = isIP(host) ? [{ address: host }] : await lookup(host, { all: true, order: "ipv4first" });
    if (!addresses.length || addresses.some(({ address }) => !publicAddress(address))) {
      throw new Error(`browser destination is not a public address: ${host}`);
    }
    const response = await new Promise<import("node:http").IncomingMessage>((resolve, reject) => {
      const request = get({
        hostname: addresses[0].address, servername: isIP(host) ? undefined : host,
        path: url.pathname + url.search, agent: false, signal,
        headers: { host: url.host, "user-agent": "Tsuki/1.0 (read-only browser)", accept: "text/html, text/plain" },
      }, resolve);
      request.once("error", reject);
    });
    try {
      const status = response.statusCode!;
      if ([301, 302, 303, 307, 308].includes(status) && response.headers.location) {
        url = pageUrl(new URL(response.headers.location, url).href);
        continue;
      }
      if (status < 200 || status >= 300) throw new Error(`browser HTTP ${status} at ${url.href}`);
      const contentType = response.headers["content-type"] ?? "";
      if (!/^text\/(html|plain)(?:\s*;|$)/i.test(contentType)) throw new Error(`unsupported page type: ${contentType}`);
      if (response.headers["content-encoding"] && response.headers["content-encoding"] !== "identity") {
        throw new Error("unsupported page content encoding");
      }
      const chunks: Buffer[] = [];
      let bytes = 0;
      for await (const chunk of response) {
        bytes += chunk.length;
        if (bytes > 4 * 1024 * 1024) throw new Error("browser document exceeds 4 MiB");
        chunks.push(chunk);
      }
      return { url: url.href, contentType, body: Buffer.concat(chunks) };
    } finally {
      response.destroy();
    }
  }
  throw new Error("too many browser redirects");
}

export async function renderDocument(source: Document, signal: AbortSignal): Promise<BrowserReading> {
  signal.throwIfAborted();
  const browser = await chromium.launch({ env: { HOME: process.env.HOME ?? "" } });
  const close = () => { void browser.close(); };
  signal.addEventListener("abort", close, { once: true });
  try {
    signal.throwIfAborted();
    const page = await browser.newPage({ offline: true, javaScriptEnabled: false, serviceWorkers: "block", acceptDownloads: false });
    const target = new URL(source.url);
    target.hash = "";
    await page.route("**/*", (route) => {
      if (route.request().isNavigationRequest() && route.request().frame() === page.mainFrame() && route.request().url() === target.href) {
        return route.fulfill({ body: source.body, contentType: source.contentType, headers: {
          "content-security-policy": "default-src 'none'; style-src 'unsafe-inline'; form-action 'none'; frame-src 'none'",
        } });
      }
      return route.abort();
    });
    await page.goto(target.href, { waitUntil: "domcontentloaded" });
    const reading = await page.evaluate(() => {
      const root = document.querySelector<HTMLElement>("main, [role=main], article") ?? document.body;
      const text = root.innerText.trim();
      const links: { text: string; url: string }[] = [];
      const seen = new Set<string>();
      for (const anchor of root.querySelectorAll<HTMLAnchorElement>("a[href]")) {
        if (links.length >= 40) break;
        if (anchor.protocol !== "https:" || anchor.username || anchor.password || anchor.port || seen.has(anchor.href)) continue;
        const label = anchor.innerText.trim();
        if (!label) continue;
        seen.add(anchor.href);
        links.push({ text: label.slice(0, 160), url: anchor.href });
      }
      return { title: document.title.slice(0, 300), text: text.slice(0, 12000), truncated: text.length > 12000, links };
    });
    if (!reading.text && !reading.links.length) throw new Error("page has no readable text or links");
    return { url: source.url, ...reading };
  } finally {
    signal.removeEventListener("abort", close);
    await browser.close();
  }
}

export async function browsePage(url: string, signal: AbortSignal): Promise<BrowserReading> {
  const deadline = AbortSignal.any([signal, AbortSignal.timeout(30000)]);
  return renderDocument(await loadDocument(url, deadline), deadline);
}
