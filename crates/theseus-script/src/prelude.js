// Installed into every fresh context before the script runs.
// hostRaw(name, argsJson) -> '{"ok":v}' | '{"err":{name,message}}' | '{"halt":true}'
(function (hostRaw, print, bindings) {
  "use strict";
  const HALT = Object.freeze({ halted: true });

  class HostError extends Error {
    constructor(name, message) {
      super(message);
      this.name = name;
    }
  }

  const call = (name, args) => {
    const r = JSON.parse(hostRaw(name, JSON.stringify(args)));
    if ("ok" in r) return r.ok;
    if ("err" in r) throw new HostError(r.err.name, r.err.message);
    throw HALT;
  };

  for (const name of bindings) {
    const path = name.split(".");
    let target = globalThis;
    for (const key of path.slice(0, -1)) target = target[key] ??= {};
    target[path[path.length - 1]] = (...args) => {
      try {
        return Promise.resolve(call(name, args));
      } catch (e) {
        if (e === HALT) throw e;
        return Promise.reject(e);
      }
    };
  }

  // Deterministic shims: every source of nondeterminism is a host call, so it is journaled.
  const RealDate = Date;
  const now = () => call("Date.now", []);
  function ShimDate(...args) {
    if (!new.target) return new RealDate(now()).toString();
    return args.length === 0 ? new RealDate(now()) : new RealDate(...args);
  }
  ShimDate.prototype = RealDate.prototype;
  ShimDate.now = now;
  ShimDate.parse = RealDate.parse;
  ShimDate.UTC = RealDate.UTC;
  Object.defineProperty(RealDate.prototype, "constructor", { value: ShimDate, writable: true, configurable: true });
  globalThis.Date = ShimDate;

  let random;
  Math.random = () => {
    if (!random) {
      let [a, b, c, d] = call("Math.random", []);
      random = () => {
        // sfc32
        a |= 0; b |= 0; c |= 0; d |= 0;
        const t = (((a + b) | 0) + d) | 0;
        d = (d + 1) | 0;
        a = b ^ (b >>> 9);
        b = (c + (c << 3)) | 0;
        c = (c << 21) | (c >>> 11);
        c = (c + t) | 0;
        return (t >>> 0) / 4294967296;
      };
    }
    return random();
  };

  globalThis.crypto = Object.freeze({
    getRandomValues(view) {
      const bytes = call("crypto.getRandomValues", [view.byteLength]);
      new Uint8Array(view.buffer, view.byteOffset, view.byteLength).set(bytes);
      return view;
    },
  });

  const show = (v) => {
    if (typeof v === "string") return v;
    try {
      const s = JSON.stringify(v);
      return s === undefined ? String(v) : s;
    } catch {
      return String(v);
    }
  };
  const log = (...args) => print(args.map(show).join(" "));
  globalThis.console = Object.freeze({ log, info: log, warn: log, error: log, debug: log });

  // No clocks, timers, GC observation, or ambient I/O besides the host.
  for (const name of ["performance", "WeakRef", "FinalizationRegistry", "setTimeout", "setInterval",
                      "clearTimeout", "clearInterval", "fetch", "require", "process", "print", "gc",
                      "navigator", "os", "std"]) {
    delete globalThis[name];
  }
})
