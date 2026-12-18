import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";
import { changelogSections } from "../src/changelog.js";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const version = JSON.parse(readFileSync(path.join(root, "package.json"), "utf8")).version;

if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/.test(version)) {
  throw new Error(`Invalid semantic version: ${version}`);
}

function replaceVersion(file, pattern, label) {
  const content = readFileSync(file, "utf8");
  if (!pattern.test(content)) throw new Error(`Could not find ${label} version in ${file}`);
  writeFileSync(file, content.replace(pattern, `$1${version}$2`));
}

replaceVersion(
  path.join(root, "src-tauri", "Cargo.toml"),
  /(\[package\][\s\S]*?\nversion\s*=\s*")[^"]+("\s*\n)/,
  "Cargo package",
);
replaceVersion(
  path.join(root, "src-tauri", "Cargo.lock"),
  /(\[\[package\]\]\nname = "reqly"\nversion = ")[^"]+("\n)/,
  "Cargo lock package",
);

const changelogPath = path.join(root, "CHANGELOG.md");
const changelog = readFileSync(changelogPath, "utf8");
const sections = changelogSections(changelog);
const tag = `v${version}`;
const draft = sections.find(section => section.title === "未发布");
const files = ["src-tauri/Cargo.toml", "src-tauri/Cargo.lock"];
if (draft?.notes && !sections.some(section => section.title === tag)) {
  const newline = changelog.includes("\r\n") ? "\r\n" : "\n";
  const next = changelog.replace(/^##[ \t]+未发布[ \t]*$/m, `## 未发布${newline}${newline}## ${tag}`);
  writeFileSync(changelogPath, next);
  files.push("CHANGELOG.md");
}

// npm stages package.json and its lockfile, but not files changed by the version hook.
if (process.env.npm_command === "version" && !["", "false"].includes(process.env.npm_config_git_tag_version)
    && existsSync(path.join(root, ".git"))) {
  execFileSync("git", ["add", "--", ...files], { cwd: root });
}

console.log(`Synchronized Reqly version ${version}`);
