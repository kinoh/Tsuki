import { once, on } from "node:events";
import { WebSocket } from "ws";

export async function connect(base: string) {
  const socket = new WebSocket(new URL("/ws", base.replace(/^http/, "ws")));
  const messages = on(socket, "message", { close: ["close"] });
  await once(socket, "open");
  async function* readEvents() {
    try {
      for await (const [data] of messages) yield JSON.parse(data.toString());
    } finally {
      await messages.return?.();
      socket.close();
    }
  }
  return { socket, events: readEvents() };
}

export async function command(base: string, fields: Record<string, unknown>) {
  const { socket, events } = await connect(base);
  socket.send(JSON.stringify({ id: 1, ...fields }));
  for await (const event of events) {
    if (event.type === "result" && event.id === 1) return event;
  }
  throw new Error("connection closed before command acknowledgement");
}
