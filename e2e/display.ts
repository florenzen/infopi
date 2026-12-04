import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { DATA_DIR, DISPLAY_ADDR } from "./env.ts";

export interface DisplayEvent {
  name: string;
  data: string;
}

/** follows the display API's event stream, like the display client does */
export class DisplayEvents {
  readonly events: DisplayEvent[] = [];
  private readonly abort = new AbortController();
  private waiters: (() => void)[] = [];
  /** events before it were returned by `next` or passed over */
  private cursor = 0;

  static async connect(): Promise<DisplayEvents> {
    const display = new DisplayEvents();
    const token = readFileSync(
      resolve(DATA_DIR, "display-token"),
      "utf8",
    ).trim();
    const response = await fetch(
      `http://${DISPLAY_ADDR}/api/v1/display/events`,
      {
        headers: { authorization: `Bearer ${token}` },
        signal: display.abort.signal,
      },
    );
    if (!response.ok || !response.body) {
      throw new Error(`event stream: ${String(response.status)}`);
    }
    void display.read(response.body);
    // the stream starts with the full layout, after that it reflects changes
    await display.next("layout-changed");
    return display;
  }

  /** the next event with this name for which `matches` holds */
  async next(
    name: string,
    matches: (data: unknown) => boolean = () => true,
    timeout = 10_000,
  ): Promise<unknown> {
    const deadline = Date.now() + timeout;
    for (;;) {
      while (this.cursor < this.events.length) {
        const event = this.events[this.cursor++];
        const data: unknown = JSON.parse(event.data);
        if (event.name === name && matches(data)) {
          return data;
        }
      }
      const left = deadline - Date.now();
      if (left <= 0) {
        const names = this.events.map((event) => event.name).join(", ");
        throw new Error(
          `no ${name} event within ${String(timeout)} ms, got: ${names}`,
        );
      }
      await new Promise<void>((resolve) => {
        const timer = setTimeout(resolve, left);
        this.waiters.push(() => {
          clearTimeout(timer);
          resolve();
        });
      });
    }
  }

  close(): void {
    this.abort.abort();
  }

  private async read(body: ReadableStream<Uint8Array>): Promise<void> {
    const decoder = new TextDecoder();
    let buffer = "";
    try {
      for await (const chunk of body) {
        buffer += decoder.decode(chunk, { stream: true });
        let end;
        while ((end = buffer.indexOf("\n\n")) >= 0) {
          this.parse(buffer.slice(0, end));
          buffer = buffer.slice(end + 2);
        }
      }
    } catch (error) {
      if (!this.abort.signal.aborted) {
        throw error;
      }
    }
  }

  private parse(block: string): void {
    let name = "message";
    const data: string[] = [];
    for (const line of block.split("\n")) {
      if (line.startsWith("event:")) {
        name = line.slice(6).trim();
      } else if (line.startsWith("data:")) {
        data.push(line.slice(5).replace(/^ /, ""));
      }
    }
    // keep-alive comments have no data
    if (data.length > 0) {
      this.events.push({ name, data: data.join("\n") });
      const waiters = this.waiters;
      this.waiters = [];
      for (const wake of waiters) {
        wake();
      }
    }
  }
}
