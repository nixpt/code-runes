// Shared by test/headless.mjs and run-tasks.mjs: serve site/ on localhost
// and open the page in headless Chrome.
//
// Env: CHROME (browser binary, default /usr/bin/google-chrome-stable),
//      PROFILE (Chrome user-data dir; reuse it so the model downloads once).
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";

export const site = fileURLToPath(new URL("..", import.meta.url));

// Start serve.mjs and Chrome, open the page and wait for window.codeRunes.
// Returns { browser, page, url, close }. `log` receives page errors.
export async function openPage({ port = 8787, isolated = false, log = console.error } = {}) {
  const server = spawn(process.execPath, ["serve.mjs", String(port), ...(isolated ? ["--isolated"] : [])], {
    cwd: site,
    stdio: ["ignore", "pipe", "inherit"],
  });
  await new Promise((r) => server.stdout.once("data", r));
  let browser;
  try {
    browser = await puppeteer.launch({
      executablePath: process.env.CHROME ?? "/usr/bin/google-chrome-stable",
      headless: true,
      userDataDir: process.env.PROFILE,
      protocolTimeout: 0,
      args: ["--no-first-run", "--no-default-browser-check", "--disable-gpu"],
    });
  } catch (e) {
    server.kill();
    throw e;
  }
  const page = await browser.newPage();
  page.setDefaultTimeout(0);
  page.on("console", (m) => {
    if (m.type() === "error" || m.type() === "warn") log("[page] " + m.text());
  });
  page.on("pageerror", (e) => log("[pageerror] " + e.message));
  const url = `http://127.0.0.1:${port}/`;
  const close = async () => {
    await browser.close();
    server.kill();
  };
  return { browser, page, url, close };
}
