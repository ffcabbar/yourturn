// Builds the npm package that carries the binary for one platform.
// Usage: node platform-package.mjs <platform-arch> <path-to-binary> <output-folder>
//   for example: node platform-package.mjs darwin-arm64 target/release/yourturn dist/npm/darwin-arm64

import { chmodSync, copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const [platformArch, binary, out] = process.argv.slice(2);
if (!platformArch || !binary || !out) {
  console.error("usage: platform-package.mjs <platform-arch> <binary> <output-folder>");
  process.exit(1);
}
const [os, cpu] = platformArch.split("-");

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const version = readFileSync(join(root, "Cargo.toml"), "utf8").match(/^version = "(.+)"$/m)[1];

mkdirSync(join(out, "bin"), { recursive: true });
copyFileSync(binary, join(out, "bin", "yourturn"));
chmodSync(join(out, "bin", "yourturn"), 0o755);
copyFileSync(join(root, "LICENSE"), join(out, "LICENSE"));

writeFileSync(
  join(out, "package.json"),
  JSON.stringify(
    {
      name: `@yourturn/${platformArch}`,
      version,
      description: `The yourturn binary for ${os} ${cpu}. Install "yourturn" instead.`,
      license: "MIT",
      repository: { type: "git", url: "git+https://github.com/ffcabbar/yourturn.git" },
      os: [os],
      cpu: [cpu],
      files: ["bin"],
    },
    null,
    2
  ) + "\n"
);
writeFileSync(join(out, "README.md"), `This package holds the yourturn binary for ${os} ${cpu}.\nInstall [yourturn](https://www.npmjs.com/package/yourturn) instead.\n`);
console.log(`wrote ${out} (${version})`);
