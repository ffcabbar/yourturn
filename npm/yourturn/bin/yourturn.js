#!/usr/bin/env node
// yourturn is a native program. npm installs the right binary for this
// machine as an optional dependency; this script finds it and runs it.

const { spawnSync } = require("node:child_process");

const name = `@yourturn/${process.platform}-${process.arch}`;

let binary;
try {
  binary = require.resolve(`${name}/bin/yourturn`);
} catch {
  console.error(
    `yourturn: no prebuilt binary for ${process.platform} ${process.arch}.\n` +
      `If you have Rust, build it yourself: cargo install yourturn`
  );
  process.exit(1);
}

const result = spawnSync(binary, process.argv.slice(2), { stdio: "inherit" });
if (result.error) {
  console.error(`yourturn: ${result.error.message}`);
  process.exit(1);
}
process.exit(result.status ?? 1);
