import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";
import test from "node:test";
import releaseConfig from "./release.config.js";

// Follow semantic-release's dependency graph rather than a separately installed writer.
const require = createRequire(import.meta.url);
const requireFromSemanticRelease = createRequire(require.resolve("semantic-release"));
const { generateNotes } = await import(
  pathToFileURL(
    requireFromSemanticRelease.resolve("@semantic-release/release-notes-generator"),
  ).href
);
const { analyzeCommits } = await import(
  pathToFileURL(
    requireFromSemanticRelease.resolve("@semantic-release/commit-analyzer"),
  ).href
);

const { repositoryUrl } = releaseConfig;
const logger = { log() {}, error() {} };

test("renders complete release notes through semantic-release's actual generator", async () => {
  const plugin = releaseConfig.plugins.find(
    (entry) => Array.isArray(entry) && entry[0] === "@semantic-release/release-notes-generator",
  );
  assert.ok(plugin, "release configuration must include the notes generator");
  const commits = [
    { hash: "a".repeat(40), message: "feat: paint connected areas" },
    { hash: "b".repeat(40), message: "fix: keep saved QR masks\n\nCloses #42" },
    {
      hash: "c".repeat(40),
      message:
        "feat: change the project format\n\nBREAKING CHANGE: Projects now use format 2.",
    },
  ];
  const notes = await generateNotes(plugin[1], {
    cwd: process.cwd(),
    env: {},
    logger,
    options: { repositoryUrl },
    branch: { name: "main" },
    lastRelease: { version: "1.2.3", gitTag: "1.2.3" },
    nextRelease: { version: "2.0.0", gitTag: "2.0.0" },
    commits,
  });

  assert.match(notes, /### Features/);
  assert.match(notes, /### Bug Fixes/);
  assert.match(notes, /### .*BREAKING CHANGES/);
  assert.match(notes, /Projects now use format 2\./);
  assert.match(notes, /paint connected areas/);
  assert.match(notes, /keep saved QR masks/);
  assert.match(notes, /change the project format/);
  assert.ok(notes.includes(`${repositoryUrl}/compare/1.2.3...2.0.0`));
  assert.ok(notes.includes(`${repositoryUrl}/issues/42`));
  for (const commit of commits) {
    assert.ok(notes.includes(`${repositoryUrl}/commit/${commit.hash}`));
  }
});

test("keeps the analyzer's default release rules", async () => {
  assert.ok(releaseConfig.plugins.includes("@semantic-release/commit-analyzer"));
  for (const [message, expected] of [
    ["fix: restore the selected mask", "patch"],
    ["perf: reduce search allocations", "patch"],
    ["feat: edit priorities", "minor"],
    ["feat: change file format\n\nBREAKING CHANGE: Projects now use format 2.", "major"],
    ["docs: explain paint priorities", null],
    ["chore: refresh release tooling", null],
  ]) {
    const actual = await analyzeCommits({}, {
      cwd: process.cwd(),
      logger,
      commits: [{ hash: "d".repeat(40), message }],
    });
    assert.equal(actual, expected, message);
  }
});

test("the Cargo plugin prepares a buildable crate with only the public examples", () => {
  const plugin = "@semantic-release-cargo/semantic-release-cargo";
  assert.ok(releaseConfig.plugins.includes(plugin));
  const checkout = mkdtempSync(join(tmpdir(), "qrayon-release-"));
  const run = (command, args) => execFileSync(command, args, {
    cwd: checkout,
    encoding: "utf8",
  });
  try {
    const tracked = execFileSync("git", ["ls-files", "-z"], { encoding: "utf8" });
    for (const file of tracked.split("\0").filter(Boolean)) {
      cpSync(file, join(checkout, file));
    }
    writeFileSync(join(checkout, "examples/local-only.qrayon"), "private drawing");

    // The native plugin reads the process working directory.
    run(process.execPath, [
      "--eval",
      `require(${JSON.stringify(require.resolve(plugin))}).prepare({}, {
        nextRelease: { version: "1.2.3" },
      });`,
    ]);
    for (const file of ["Cargo.toml", "Cargo.lock"]) {
      const contents = readFileSync(join(checkout, file), "utf8");
      assert.match(contents, /name = "qrayon"\nversion = "1\.2\.3"/);
    }
    const args = ["package", "--locked", "--allow-dirty"];
    const files = run("cargo", [...args, "--list"]).trim().split("\n");
    assert.deepEqual(files.filter((name) => name.endsWith(".qrayon")), [
      "examples/heart.qrayon",
      "examples/letter-q.qrayon",
    ]);
    assert.ok(files.includes("LICENSE"));
    assert.ok(files.includes("THIRD_PARTY_NOTICES"));
    run("cargo", [...args, "--target-dir", join(process.cwd(), "target")]);
  } finally {
    rmSync(checkout, { recursive: true, force: true });
  }
});
