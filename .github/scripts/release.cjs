// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors
//
// Release decisions for .github/workflows/release.yml (spec section 9.6),
// ported from T3 Code's .github/scripts/check-nightly-release.cjs:
// - a scheduled nightly is built only if main has commits the last nightly
//   didn't ship, and at least MINIMUM_GAP after it;
// - a stable release builds exactly the commit the latest nightly shipped;
// - nightly and stable builds only ever come from the default branch.

const MINIMUM_GAP_MS = 6 * 60 * 60 * 1000;

const isNightlyTag = (tag) => /^v\d+\.\d+\.\d+-nightly\.\d{8}\.\d+$/.test(tag);

// Only the fields the gate reads; the REST list also returns every asset.
const RELEASES_QUERY = `
  query ($owner: String!, $repo: String!, $cursor: String) {
    repository(owner: $owner, name: $repo) {
      releases(first: 100, after: $cursor, orderBy: { field: CREATED_AT, direction: DESC }) {
        pageInfo { hasNextPage endCursor }
        nodes { tagName isDraft publishedAt }
      }
    }
  }
`;

function defaultBranch(context) {
  const branch = context.payload.repository?.default_branch;
  if (!branch) throw new Error("GitHub did not provide the repository's default branch.");
  return branch;
}

async function assertOnDefaultBranch({ github, context, sha }) {
  const branch = defaultBranch(context);
  const { data } = await github.rest.repos.compareCommitsWithBasehead({
    ...context.repo,
    basehead: `${sha}...${branch}`,
    per_page: 1,
  });
  if (data.status !== "ahead" && data.status !== "identical") {
    throw new Error(`Commit ${sha} is not on ${branch} (${data.status}).`);
  }
}

/** The published nightly with the newest publication time. */
async function latestNightly({ github, context }) {
  let latest;
  let cursor = null;
  do {
    const { repository } = await github.graphql(RELEASES_QUERY, { ...context.repo, cursor });
    const { nodes, pageInfo } = repository.releases;
    for (const r of nodes) {
      if (r.isDraft || !r.publishedAt || !isNightlyTag(r.tagName)) continue;
      if (!latest || Date.parse(r.publishedAt) > Date.parse(latest.publishedAt)) latest = r;
    }
    cursor = pageInfo.hasNextPage ? pageInfo.endCursor : null;
  } while (cursor);
  return latest;
}

/** Whether a scheduled run should publish a nightly of `context.sha`. */
async function nightlyDue({ github, context, core, now = Date.now() }) {
  const last = await latestNightly({ github, context });
  if (!last) {
    core.info("No nightly published yet: building the first one.");
    return true;
  }
  if (now - Date.parse(last.publishedAt) < MINIMUM_GAP_MS) {
    core.info(`${last.tagName} was published less than six hours ago: skipping.`);
    return false;
  }
  const { data } = await github.rest.repos.compareCommitsWithBasehead({
    ...context.repo,
    basehead: `${last.tagName}...${context.sha}`,
    per_page: 1,
  });
  if (data.status !== "ahead") {
    core.info(`No new commits since ${last.tagName} (${data.status}): skipping.`);
    return false;
  }
  core.info(`New commits since ${last.tagName}: building a nightly.`);
  return true;
}

/** The commit and base version the latest nightly shipped (what stable promotes). */
async function latestNightlyCommit({ github, context, core }) {
  const last = await latestNightly({ github, context });
  if (!last) throw new Error("No published nightly: a stable release promotes the latest nightly's commit.");
  const { data: commit } = await github.rest.repos.getCommit({ ...context.repo, ref: last.tagName });
  const version = /^v(\d+\.\d+\.\d+)-nightly\./.exec(last.tagName)[1];
  core.info(`${last.tagName} shipped ${commit.sha}; stable will be ${version}.`);
  return { tag: last.tagName, sha: commit.sha, version };
}

module.exports = { assertOnDefaultBranch, latestNightly, nightlyDue, latestNightlyCommit, isNightlyTag };
