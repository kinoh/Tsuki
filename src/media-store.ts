import { createHash } from "node:crypto";
import { closeSync, fsyncSync, mkdirSync, openSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Logger } from "./agent.ts";
import type { StoredImage } from "./openai-models.ts";

/** 1 回の入力で受け付ける画像の上限。API 契約と同じ値 */
export const IMAGE_LIMITS = { maxImages: 4, maxBytes: 4 * 1024 * 1024 } as const;

const IMAGE_TYPES: Record<string, { extension: string; matches: (data: Buffer) => boolean }> = {
  "image/png": { extension: "png", matches: (d) => d.subarray(0, 8).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])) },
  "image/jpeg": { extension: "jpg", matches: (d) => d[0] === 0xff && d[1] === 0xd8 && d[2] === 0xff },
  "image/webp": { extension: "webp", matches: (d) => d.subarray(0, 4).toString("latin1") === "RIFF" && d.subarray(8, 12).toString("latin1") === "WEBP" },
  "image/gif": { extension: "gif", matches: (d) => /^GIF8[79]a$/.test(d.subarray(0, 6).toString("latin1")) },
};
export const IMAGE_MIME_TYPES = Object.keys(IMAGE_TYPES);

export class ImageRejectedError extends Error {}

/**
 * ユーザーが見せた画像。内容の SHA-256 を ID にし、同じ画像は一度だけ保存する。
 * directory が null ならプロセスの中だけに置く。
 */
export class MediaStore {
  private readonly directory: string | null;
  private readonly logger: Logger;
  private readonly memory = new Map<string, StoredImage>();

  constructor(directory: string | null, logger: Logger) {
    this.directory = directory;
    this.logger = logger;
    if (directory) mkdirSync(directory, { recursive: true, mode: 0o700 });
  }

  /** base64 の画像を検証して保存し、ID を返す。不正な画像は ImageRejectedError */
  put(mimeType: string, base64: string): string {
    const type = IMAGE_TYPES[mimeType];
    if (!type) throw new ImageRejectedError(`unsupported image type: ${mimeType}`);
    const data = Buffer.from(base64, "base64");
    if (!data.length || data.toString("base64") !== base64) throw new ImageRejectedError("image data must be canonical base64");
    if (data.length > IMAGE_LIMITS.maxBytes) throw new ImageRejectedError(`image exceeds ${IMAGE_LIMITS.maxBytes} bytes`);
    if (!type.matches(data)) throw new ImageRejectedError(`image data does not match ${mimeType}`);
    const id = createHash("sha256").update(data).digest("hex");
    if (this.directory) {
      const path = join(this.directory, `${id}.${type.extension}`);
      const temporary = `${path}.${process.pid}.tmp`;
      writeFileSync(temporary, data, { mode: 0o600, flush: true });
      renameSync(temporary, path);
      const directory = openSync(this.directory, "r");
      try { fsyncSync(directory); } finally { closeSync(directory); }
    } else {
      this.memory.set(id, { mimeType, data });
    }
    this.logger.log("image_stored", { id, mimeType, bytes: data.length });
    return id;
  }

  get(id: string): StoredImage | undefined {
    if (!/^[0-9a-f]{64}$/.test(id)) return undefined;
    if (!this.directory) return this.memory.get(id);
    for (const [mimeType, type] of Object.entries(IMAGE_TYPES)) {
      try {
        return { mimeType, data: readFileSync(join(this.directory, `${id}.${type.extension}`)) };
      } catch (error) {
        if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
      }
    }
    return undefined;
  }
}
