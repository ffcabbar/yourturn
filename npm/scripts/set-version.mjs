// Copies the version from Cargo.toml into the main npm package, and copies
// the README and LICENSE next to it, so there is one source of truth.

import { copyFileSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const version = readFileSync(join(root, "Cargo.toml"), "utf8").match(/^version = "(.+)"$/m)[1];

const file = join(root, "npm", "yourturn", "package.json");
const pkg = JSON.parse(readFileSync(file, "utf8"));
pkg.version = version;
for (const name of Object.keys(pkg.optionalDependencies)) {
  pkg.optionalDependencies[name] = version;
}
writeFileSync(file, JSON.stringify(pkg, null, 2) + "\n");

copyFileSync(join(root, "README.md"), join(root, "npm", "yourturn", "README.md"));
copyFileSync(join(root, "LICENSE"), join(root, "npm", "yourturn", "LICENSE"));
console.log(`npm/yourturn is now ${version}`);
