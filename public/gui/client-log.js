// 端末内の動作ログ。不具合の調査用に直近の分だけを localStorage に残し、画面で検索・コピーできる。
// 認証情報や画像の本文は残さない。
const clientLog = (() => {
  const KEY = "tsuki:client-logs";
  const LIMIT = 500;
  const SECRET = /token|authorization|password|secret|cookie/i;
  const listeners = new Set();

  function read() {
    try {
      const parsed = JSON.parse(localStorage.getItem(KEY) ?? "[]");
      return Array.isArray(parsed) ? parsed : [];
    } catch (error) {
      console.error("[client-log] stored logs are unreadable and were reset", error);
      localStorage.removeItem(KEY);
      return [];
    }
  }

  function serialize(data) {
    if (data === undefined) return undefined;
    try {
      return JSON.stringify(data, (key, value) => {
        if (SECRET.test(key)) return "***";
        if (key === "data" && typeof value === "string" && value.length > 200) return `[${value.length} chars omitted]`;
        return value instanceof Error ? { name: value.name, message: value.message } : value;
      });
    } catch (error) {
      return `[unserializable: ${error.message}]`;
    }
  }

  function log(level, scope, message, data) {
    const entry = { at: new Date().toISOString(), level, scope, message };
    const detail = serialize(data);
    if (detail !== undefined) entry.data = detail;
    const entries = read();
    entries.push(entry);
    try {
      localStorage.setItem(KEY, JSON.stringify(entries.slice(-LIMIT)));
    } catch (error) {
      console.error("[client-log] could not store a log entry", error);
    }
    (level === "error" ? console.error : level === "warn" ? console.warn : console.info)(`[${scope}] ${message}`, data ?? "");
    for (const listener of listeners) listener(entry);
  }

  function format(entry) {
    return `${entry.at} ${entry.level.toUpperCase()} ${entry.scope} ${entry.message}${entry.data ? ` ${entry.data}` : ""}`;
  }

  return {
    log,
    format,
    entries: read,
    clear() { localStorage.removeItem(KEY); for (const listener of listeners) listener(null); },
    subscribe(listener) { listeners.add(listener); return () => listeners.delete(listener); },
  };
})();
