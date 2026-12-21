import semanticRelease, { getLogger, resolveConfig, resolveEnvCi } from "@semantic-release/core";

// Core loads our configured plugins without installing the npm publisher.
// It leaves the CLI's CI guards to the caller.
export async function releaseContext(env) {
  if (
    env.GITHUB_ACTIONS !== "true" ||
    env.GITHUB_EVENT_NAME !== "push" ||
    env.GITHUB_REPOSITORY !== "cmeister2/qrayon" ||
    env.GITHUB_REF !== "refs/heads/main"
  ) {
    throw new Error("QRayon releases require a GitHub Actions push to main.");
  }

  const cwd = process.cwd();
  const { stdout, stderr } = process;
  const context = {
    cwd,
    env,
    stdout,
    stderr,
    envCi: resolveEnvCi({ cwd, env }),
    logger: getLogger({ stdout, stderr }),
  };
  const { options, plugins } = await resolveConfig(context, {}, { buildPlugins: true });
  return { context: { ...context, options }, plugins };
}

if (import.meta.main) {
  await semanticRelease(await releaseContext(process.env));
}
