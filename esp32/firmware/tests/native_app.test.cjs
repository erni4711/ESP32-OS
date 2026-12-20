const test = require("node:test");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFileSync } = require("node:child_process");

test("native app allocation enforces image size and aligned PSRAM reserve", () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "esp32os-app-"));
  const headers = [
    "esp_heap_caps.h", "esp_attr.h", "esp_err.h", "esp_log.h", "esp32p4/rom/cache.h",
    "esp_private/cache_utils.h", "freertos/FreeRTOS.h", "freertos/semphr.h", "freertos/task.h", "sdkconfig.h",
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
      path.join(__dirname, "native_app_test.c"), "-o", executable,
    ], { stdio: "pipe" });
    execFileSync(executable, { stdio: "pipe" });
  } finally {
    for (const header of headers) fs.unlinkSync(path.join(directory, header));
    if (fs.existsSync(executable)) fs.unlinkSync(executable);
    fs.rmdirSync(path.join(directory, "esp32p4", "rom"));
    fs.rmdirSync(path.join(directory, "esp32p4"));
    fs.rmdirSync(path.join(directory, "esp_private"));
    fs.rmdirSync(path.join(directory, "freertos"));
    fs.rmdirSync(directory);
  }
});
