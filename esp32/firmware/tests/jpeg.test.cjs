const test = require("node:test");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFileSync } = require("node:child_process");

test("native RGB565 and compact YUV420 select expected formats and clean up", () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "esp32os-jpeg-"));
  const headers = [
    "driver/jpeg_decode.h", "esp_heap_caps.h", "esp_private/esp_cache_private.h",
    "freertos/FreeRTOS.h", "freertos/semphr.h", "hal/efuse_hal.h",
  ];
  const executable = path.join(directory, process.platform === "win32" ? "test.exe" : "test");
  try {
    for (const header of headers) {
      const file = path.join(directory, header);
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, "");
    }
    execFileSync(process.env.CC || "gcc", [
      "-std=c11", "-Wall", "-Wextra", "-Werror", "-I", directory,
      path.join(__dirname, "jpeg_test.c"), "-o", executable,
    ], { stdio: "pipe" });
    execFileSync(executable, { stdio: "pipe" });
  } finally {
    fs.rmSync(directory, { recursive: true, force: true });
  }
});

test("native JPEG RGB565 scaling handles colors, padding and grayscale", () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "esp32os-jpeg-pixels-"));
  const source = path.join(directory, "jpeg_pixels.rs");
  const executable = path.join(directory, process.platform === "win32" ? "test.exe" : "test");
  try {
    const firmware = fs.readFileSync(path.join(__dirname, "..", "src", "jpeg.rs"), "utf8");
    const start = firmware.indexOf("struct NativeZiel");
    const end = firmware.indexOf("/// Decode baseline JPEG", start);
    if (start < 0 || end < 0) throw new Error("Cannot locate native JPEG pixel adapter");
    fs.writeFileSync(source, "use core::ffi::c_void;\n" + firmware.slice(start, end));
    execFileSync("rustc", ["--edition=2024", "--test", source, "-o", executable], { stdio: "pipe" });
    execFileSync(executable, { stdio: "pipe" });
  } finally {
    if (fs.existsSync(source)) fs.unlinkSync(source);
    if (fs.existsSync(executable)) fs.unlinkSync(executable);
    const pdb = path.join(directory, "test.pdb");
    if (fs.existsSync(pdb)) fs.unlinkSync(pdb);
    fs.rmdirSync(directory);
  }
});
