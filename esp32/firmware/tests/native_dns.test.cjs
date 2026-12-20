const test = require("node:test");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFileSync } = require("node:child_process");

test("native DNS retains abandoned callback slots", () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "esp32os-dns-"));
  const headers = [
    "freertos/FreeRTOS.h", "freertos/task.h", "lwip/dns.h", "lwip/ip_addr.h", "lwip/tcpip.h"
  ];
  const executable = path.join(directory, process.platform === "win32" ? "test.exe" : "test");
  try {
    for (const header of headers) {
      const file = path.join(directory, header);
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, "");
    }
    execFileSync(process.env.CC || "gcc", [
      "-std=c11", "-Wall", "-Wextra", "-Werror",
      "-I", directory, "-I", path.join(__dirname, "..", "komponenten", "esp32os"),
      path.join(__dirname, "native_dns_test.c"), "-o", executable
    ], { stdio: "pipe" });
    execFileSync(executable, { stdio: "pipe" });
  } finally {
    for (const header of headers) fs.unlinkSync(path.join(directory, header));
    if (fs.existsSync(executable)) fs.unlinkSync(executable);
    fs.rmdirSync(path.join(directory, "freertos"));
    fs.rmdirSync(path.join(directory, "lwip"));
    fs.rmdirSync(directory);
  }
});
