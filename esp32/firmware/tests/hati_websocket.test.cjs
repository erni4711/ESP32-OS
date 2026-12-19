const test = require("node:test");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFileSync } = require("node:child_process");

test("WebSocket transport handles internally consumed control frames", () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "hati-websocket-"));
  const headers = [
    "esp_crt_bundle.h", "esp_timer.h", "esp_transport.h",
    "esp_transport_ssl.h", "esp_transport_tcp.h", "esp_transport_ws.h", "http_parser.h"
  ];
  const executable = path.join(directory, process.platform === "win32" ? "test.exe" : "test");
  try {
    for (const header of headers) fs.writeFileSync(path.join(directory, header), "");
    execFileSync(process.env.CC || "gcc", [
      "-std=c11", "-Wall", "-Wextra", "-Werror",
      "-I", directory, "-I", path.join(__dirname, "..", "komponenten", "esp32os"),
      path.join(__dirname, "hati_websocket_test.c"), "-o", executable
    ], { stdio: "pipe" });
    execFileSync(executable, { stdio: "pipe" });
  } finally {
    for (const file of [...headers.map(header => path.join(directory, header)), executable]) {
      if (fs.existsSync(file)) fs.unlinkSync(file);
    }
    fs.rmdirSync(directory);
  }
});
