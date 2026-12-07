// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { DATA_DIR, DISPLAY_ADDR } from "./env.ts";

export interface DisplayEvent {
  name: string;
  data: string;
}

/** the parts of a pane's view the tests look at */
export interface PaneEvent {
  instance_id: string;
  layout: { kind: string; stop?: string };
}

interface SnapshotEvent {
  pages: { title: string; panes: PaneEvent[] }[];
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
    return this.find(
      (event) => {
        if (event.name !== name) {
          return undefined;
        }
        const data: unknown = JSON.parse(event.data);
        return matches(data) ? data : undefined;
      },
      `${name} event`,
      timeout,
    );
  }

  /**
   * The next state of the first pane on the page with this title for which `matches`
   * holds, from a whole snapshot or from an update of that pane alone.
   */
  async pane(
    page: string,
    matches: (pane: PaneEvent) => boolean,
    timeout = 10_000,
  ): Promise<PaneEvent> {
    let id: string | undefined;
    return this.find(
      (event) => {
        let panes: PaneEvent[] = [];
        if (event.name === "layout-changed") {
          const snapshot = JSON.parse(event.data) as SnapshotEvent;
          panes = snapshot.pages
            .filter((p) => p.title === page)
            .flatMap((p) => p.panes);
          id = panes[0]?.instance_id ?? id;
        } else if (event.name === "pane-updated") {
          panes = [JSON.parse(event.data) as PaneEvent];
        }
        return panes.find((pane) => pane.instance_id === id && matches(pane));
      },
      `pane on page ${page}`,
      timeout,
    );
  }

  /** the first value `pick` returns for the events from the last one looked at on */
  private async find<T>(
    pick: (event: DisplayEvent) => T | undefined,
    what: string,
    timeout: number,
  ): Promise<T> {
    const deadline = Date.now() + timeout;
    for (;;) {
      while (this.cursor < this.events.length) {
        const found = pick(this.events[this.cursor++]);
        if (found !== undefined) {
          return found;
        }
      }
      const left = deadline - Date.now();
      if (left <= 0) {
        const names = this.events.map((event) => event.name).join(", ");
        throw new Error(
          `no ${what} within ${String(timeout)} ms, got: ${names}`,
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
