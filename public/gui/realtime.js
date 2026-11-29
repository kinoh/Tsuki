// One socket per page. Pending commands have an unknown outcome after a disconnect.
function connectRealtime({ onEvent, onDisconnect, onOpen }) {
  const url = new URL("/ws", location.href);
  url.protocol = location.protocol === "https:" ? "wss:" : "ws:";
  const pending = new Map();
  let socket;
  let nextId = 1;
  let retryTimer;
  let active = true;

  function connect() {
    const connection = new WebSocket(url);
    socket = connection;
    connection.onopen = () => onOpen?.();
    connection.onmessage = ({ data }) => {
      const event = JSON.parse(data);
      if (event.type !== "result") {
        onEvent(event);
        return;
      }
      const request = pending.get(event.id);
      if (!request) return;
      pending.delete(event.id);
      if (event.ok) request.resolve();
      else request.reject(new Error(event.error));
    };
    connection.onclose = () => {
      if (connection !== socket) return;
      socket = undefined;
      for (const request of pending.values()) request.reject(new Error("接続が切れたため受付結果は不明"));
      pending.clear();
      onDisconnect();
      if (active) retryTimer = setTimeout(connect, 1000);
    };
  }

  window.addEventListener("pagehide", () => {
    active = false;
    clearTimeout(retryTimer);
    socket?.close();
  });
  window.addEventListener("pageshow", () => {
    if (!active) {
      active = true;
      if (!socket) connect();
    }
  });
  connect();
  return function command(type, fields) {
    return new Promise((resolve, reject) => {
      if (socket?.readyState !== WebSocket.OPEN) throw new Error("未接続");
      const id = nextId++;
      socket.send(JSON.stringify({ ...fields, type, id }));
      pending.set(id, { resolve, reject });
    });
  };
}
