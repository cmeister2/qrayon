/** Publish the Rust crate and its GitHub release under the same SemVer tag. */
export default {
  branches: ["main"],
  repositoryUrl: "https://github.com/cmeister2/qrayon",
  tagFormat: "${version}",
  plugins: [
    "@semantic-release/commit-analyzer",
    [
      "@semantic-release/release-notes-generator",
      { preset: "conventionalcommits" },
    ],
    "@semantic-release-cargo/semantic-release-cargo",
    [
      "@semantic-release/github",
      {
        successCommentCondition: false,
        failCommentCondition: false,
        releasedLabels: false,
      },
    ],
  ],
};
