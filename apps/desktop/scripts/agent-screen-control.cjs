const net = require("node:net");
const os = require("node:os");
const path = require("node:path");

class AgentScreenControl {
  constructor(
    socketPath = path.join(
      os.homedir(),
      "Library",
      "Application Support",
      "Agent Screen",
      "control.sock",
    ),
  ) {
    this.socketPath = socketPath;
    this.socket = null;
    this.buffer = "";
    this.lines = [];
    this.waiters = [];
    this.nextId = 1;
  }

  connect(timeoutMs = 10_000) {
    if (this.socket) return Promise.resolve();
    return new Promise((resolve, reject) => {
      const socket = net.createConnection(this.socketPath);
      const timeout = setTimeout(() => {
        socket.destroy();
        reject(new Error("Agent Screen control connection timed out"));
      }, timeoutMs);
      socket.once("connect", () => {
        clearTimeout(timeout);
        this.socket = socket;
        resolve();
      });
      socket.once("error", (error) => {
        clearTimeout(timeout);
        if (!this.socket) reject(error);
        else this.failAll(error);
      });
      socket.on("data", (chunk) => this.receive(chunk));
      socket.on("close", () => {
        this.socket = null;
        this.failAll(new Error("Agent Screen control connection closed"));
      });
    });
  }

  receive(chunk) {
    this.buffer += chunk.toString("utf8");
    for (;;) {
      const newline = this.buffer.indexOf("\n");
      if (newline < 0) return;
      const line = this.buffer.slice(0, newline);
      this.buffer = this.buffer.slice(newline + 1);
      if (!line.trim()) continue;
      let message;
      try {
        message = JSON.parse(line);
      } catch {
        continue;
      }
      const waiter = this.waiters.find((entry) => entry.id === message.id);
      if (waiter) {
        this.waiters.splice(this.waiters.indexOf(waiter), 1);
        clearTimeout(waiter.timeout);
        if (message.error) {
          waiter.reject(
            new Error(
              `Agent Screen ${waiter.method} failed: ${message.error.code}: ${message.error.message}`,
            ),
          );
        } else {
          waiter.resolve(message.result ?? {});
        }
      } else {
        this.lines.push(message);
      }
    }
  }

  failAll(error) {
    for (const waiter of this.waiters.splice(0)) {
      clearTimeout(waiter.timeout);
      waiter.reject(error);
    }
  }

  call(method, params, timeoutMs = 10_000) {
    if (!this.socket)
      return Promise.reject(new Error("Agent Screen control is not connected"));
    const id = this.nextId;
    this.nextId += 1;
    return new Promise((resolve, reject) => {
      const timeout = setTimeout(() => {
        this.waiters = this.waiters.filter((entry) => entry.id !== id);
        reject(
          new Error(`Agent Screen ${method} timed out after ${timeoutMs} ms`),
        );
      }, timeoutMs);
      this.waiters.push({ id, method, resolve, reject, timeout });
      this.socket.write(
        `${JSON.stringify({ id, method, params })}\n`,
        (error) => {
          if (!error) return;
          this.waiters = this.waiters.filter((entry) => entry.id !== id);
          clearTimeout(timeout);
          reject(error);
        },
      );
    });
  }

  close() {
    if (!this.socket) return;
    this.socket.end();
    this.socket = null;
  }
}

module.exports = { AgentScreenControl };
