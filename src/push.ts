import { createSign } from "node:crypto";
import { readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Logger } from "./agent.ts";

const FCM_SCOPE = "https://www.googleapis.com/auth/firebase.messaging";
/** FCM の通知本文に載せる最大文字数。超えた分は省略記号に置き換える */
const BODY_LIMIT = 1000;

type ServiceAccount = { project_id: string; client_email: string; private_key: string; token_uri: string };

export function loadServiceAccount(path: string): ServiceAccount {
  const raw = JSON.parse(readFileSync(path, "utf8")) as Record<string, unknown>;
  for (const key of ["project_id", "client_email", "private_key", "token_uri"]) {
    if (typeof raw[key] !== "string" || !(raw[key] as string).trim()) throw new Error(`${path}: "${key}" is missing or invalid`);
  }
  return raw as ServiceAccount;
}

/** 端末の登録。dataDir があればファイルに残す */
export class PushTokens {
  private readonly path: string | null;
  private readonly tokens: Map<string, { registeredAt: string }>;
  private readonly logger: Logger;

  constructor(directory: string | null, logger: Logger) {
    this.path = directory === null ? null : join(directory, "push-tokens.json");
    this.logger = logger;
    this.tokens = new Map();
    if (!this.path) return;
    try {
      const raw = JSON.parse(readFileSync(this.path, "utf8")) as { tokens?: unknown };
      if (!Array.isArray(raw.tokens)) throw new Error(`${this.path}: "tokens" is missing or invalid`);
      for (const [i, item] of raw.tokens.entries()) {
        if (typeof item?.token !== "string" || typeof item?.registeredAt !== "string") throw new Error(`${this.path}: "tokens[${i}]" is invalid`);
        this.tokens.set(item.token, { registeredAt: item.registeredAt });
      }
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
    }
  }

  list(): string[] {
    return [...this.tokens.keys()];
  }

  add(token: string, at: string): void {
    const added = !this.tokens.has(token);
    this.tokens.set(token, { registeredAt: at });
    this.save();
    this.logger.log("push_token_registered", { added, tokens: this.tokens.size });
  }

  remove(token: string, reason: string): void {
    if (!this.tokens.delete(token)) return;
    this.save();
    this.logger.log("push_token_removed", { reason, tokens: this.tokens.size });
  }

  private save(): void {
    if (!this.path) return;
    const temporary = `${this.path}.${process.pid}.tmp`;
    const tokens = [...this.tokens].map(([token, { registeredAt }]) => ({ token, registeredAt }));
    writeFileSync(temporary, `${JSON.stringify({ tokens }, null, 2)}\n`, { mode: 0o600, flush: true });
    renameSync(temporary, this.path);
  }
}

/** FCM HTTP v1 API で通知を送る。アクセストークンは期限の 1 分前まで使い回す */
export class FcmSender {
  private readonly account: ServiceAccount;
  private readonly logger: Logger;
  private readonly fetch: typeof globalThis.fetch;
  private accessToken: { value: string; expiresAt: number } | null = null;

  constructor(account: ServiceAccount, logger: Logger, fetch: typeof globalThis.fetch = globalThis.fetch) {
    this.account = account;
    this.logger = logger;
    this.fetch = fetch;
  }

  /** 無効になった端末は "unregistered" で返す。それ以外の失敗は例外 */
  async send(token: string, title: string, body: string, tag: string): Promise<"sent" | "unregistered"> {
    const text = body.length > BODY_LIMIT ? `${body.slice(0, BODY_LIMIT - 1)}…` : body;
    const response = await this.fetch(`https://fcm.googleapis.com/v1/projects/${encodeURIComponent(this.account.project_id)}/messages:send`, {
      method: "POST",
      headers: { authorization: `Bearer ${await this.token()}`, "content-type": "application/json" },
      body: JSON.stringify({
        message: {
          token,
          notification: { title, body: text },
          // 同じ tag の通知は置き換わり、届いていない分は collapse_key でまとまる。
          android: { collapse_key: tag, priority: "high", notification: { tag } },
        },
      }),
    });
    if (response.ok) return "sent";
    const detail = await response.text();
    if (response.status === 404 || /"errorCode"\s*:\s*"UNREGISTERED"/.test(detail)) return "unregistered";
    throw new Error(`FCM send failed with HTTP ${response.status}: ${detail}`);
  }

  private async token(): Promise<string> {
    const now = Date.now();
    if (this.accessToken && this.accessToken.expiresAt - 60_000 > now) return this.accessToken.value;
    const issuedAt = Math.floor(now / 1000);
    const encode = (value: unknown) => Buffer.from(JSON.stringify(value)).toString("base64url");
    const unsigned = `${encode({ alg: "RS256", typ: "JWT" })}.${encode({
      iss: this.account.client_email, scope: FCM_SCOPE, aud: this.account.token_uri, iat: issuedAt, exp: issuedAt + 3600,
    })}`;
    const signature = createSign("RSA-SHA256").update(unsigned).sign(this.account.private_key).toString("base64url");
    const response = await this.fetch(this.account.token_uri, {
      method: "POST",
      headers: { "content-type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({ grant_type: "urn:ietf:params:oauth:grant-type:jwt-bearer", assertion: `${unsigned}.${signature}` }),
    });
    if (!response.ok) throw new Error(`FCM access token request failed with HTTP ${response.status}: ${await response.text()}`);
    const body = await response.json() as { access_token?: unknown; expires_in?: unknown };
    if (typeof body.access_token !== "string" || typeof body.expires_in !== "number") throw new Error("FCM access token response is invalid");
    this.accessToken = { value: body.access_token, expiresAt: now + body.expires_in * 1000 };
    this.logger.log("push_access_token_issued", { expiresInSeconds: body.expires_in });
    return body.access_token;
  }
}
