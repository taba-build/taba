import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { beforeEach, describe, expect, onTestFinished, test } from "vitest";

import type { Transport } from "@taba-build/rpc";
import connect from "./bindings/index.js";
import {
  waitForDrop,
  echo,
  echoIter,
  exit,
  fail,
  hang,
  hangIter,
  waitForStart,
} from "./bindings/stdio/index.js";

/** Starts `main.rs` and talks to it over stdin and stdout. */
const stdio: Transport = {
  async connect() {
    const rust = spawn("cargo", ["run", "--quiet", "--package", "stdio"], {
      stdio: ["pipe", "pipe", "inherit"],
    });
    onTestFinished(() => void rust.stdin.end());
    const answers = createInterface(rust.stdout)[Symbol.asyncIterator]();
    return {
      async send(body) {
        const text = new TextDecoder().decode(body);

        // Rust reads a line per send. JSON.stringify handles escaping
        rust.stdin.write(`${JSON.stringify(text)}\n`);
      },
      async poll() {
        const { done, value } = await answers.next();
        if (done) throw new Error("Rust exited");
        return JSON.parse(value);
      },
    };
  },
};

beforeEach(() => connect(stdio));

describe("a call", () => {
  test("resolves with its handler's result", async () => {
    expect(await echo(42)).toEqual({ ok: true, value: 42 });
    expect(await fail("no")).toEqual({ ok: false, error: "no" });
  });

  test("drops its handler when aborted", async () => {
    const controller = new AbortController();
    const hanging = hang(controller);
    await waitForStart();

    controller.abort("not needed");
    await expect(hanging).rejects.toBe("not needed");
    await waitForDrop();
  });

  test("rejects when already aborted", async () => {
    const signal = AbortSignal.abort("not needed");
    await expect(echo(42, { signal })).rejects.toBe("not needed");
  });

  test("rejects when Rust goes away", async () => {
    await expect(exit()).rejects.toThrow();
  });
});

describe("a for await loop", () => {
  test("gets every value, then the error that ended it", async () => {
    const { signal } = new AbortController();
    const results = [];
    for await (const result of echoIter({ values: [3, 6], error: "no" }, { signal })) {
      results.push(result);
    }

    expect(results).toEqual([
      { ok: true, value: 3 },
      { ok: true, value: 6 },
      { ok: false, error: "no" },
    ]);
  });

  test("drops its stream on break", async () => {
    for await (const _ of hangIter(new AbortController())) break;
    await waitForDrop();
  });

  test("drops its stream when aborted while waiting", async () => {
    const controller = new AbortController();
    const values = hangIter(controller);
    await values.next();
    const hanging = values.next();

    controller.abort("not needed");
    await expect(hanging).rejects.toBe("not needed");
    await waitForDrop();
  });
});
