const test = require("node:test");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFileSync } = require("node:child_process");

test("controlled HTTP preserves target identity and rejects unsafe logging", () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "esp32os-http-"));
  const include = path.join(directory, "native_http_under_test.inc");
  const executable = path.join(directory, process.platform === "win32" ? "test.exe" : "test");
  try {
    const source = fs.readFileSync(path.join(__dirname, "..", "komponenten", "esp32os", "update.c"), "utf8");
    const start = source.indexOf("static esp_http_client_handle_t oeffnen(");
    const end = source.indexOf("// ---- Schreib-Task:", start);
    if (start < 0 || end < 0) throw new Error("Cannot locate HTTP adapter in update.c");
    fs.writeFileSync(include, source.slice(start, end));
    for (const level of [3, 4]) {
      execFileSync(process.env.CC || "gcc", [
        "-std=c11", "-Wall", "-Wextra", "-Werror", `-DCONFIG_LOG_MAXIMUM_LEVEL=${level}`,
        "-I", directory, "-I", path.join(__dirname, "..", "komponenten", "esp32os"),
        path.join(__dirname, "native_http_test.c"), "-o", executable
      ], { stdio: "pipe" });
      execFileSync(executable, { stdio: "pipe" });
    }
  } finally {
    if (fs.existsSync(include)) fs.unlinkSync(include);
    if (fs.existsSync(executable)) fs.unlinkSync(executable);
    fs.rmdirSync(directory);
  }
});
