const test = require("node:test");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFileSync } = require("node:child_process");

test("framebuffer DMA waits for completion and retains timed-out transfers safely", () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "esp32os-frame-copy-"));
  const headers = [
    "esp_err.h", "esp_async_fbcpy.h", "esp_cache.h", "esp_check.h",
    "esp_heap_caps.h", "freertos/FreeRTOS.h", "freertos/semphr.h",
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
      path.join(__dirname, "frame_copy_test.c"), "-o", executable,
    ], { stdio: "pipe" });
    execFileSync(executable, { stdio: "pipe" });
  } finally {
    for (const header of headers) fs.unlinkSync(path.join(directory, header));
    if (fs.existsSync(executable)) fs.unlinkSync(executable);
    fs.rmdirSync(path.join(directory, "freertos"));
    fs.rmdirSync(directory);
  }
});
