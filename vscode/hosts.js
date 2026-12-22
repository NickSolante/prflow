// The code hosts PR Flow can work with, behind one interface: GitHub.com, GitHub Enterprise (GHE.com and
// Server) and GitLab (GitLab.com and self-managed). Everything that differs between them lives here.
// This file knows nothing about VS Code, so it can be tested on its own (see test/hosts.test.js).
const crypto = require('crypto');

const GITHUB = { kind: 'github', host: 'github.com' };

/** { host, owner, repo } from a git remote URL (ssh or https), or null. GitLab groups can nest, so owner may hold slashes. */
function parseRemote(url) {
  const text = String(url).trim();
  // https://host[:port]/path keeps its port; ssh://git@host[:port]/path does not, since that port is not the website's.
  const m = /^https?:\/\/(?:[^@/]*@)?([^/]+)\/(.+)$/i.exec(text)
    || /^ssh:\/\/(?:[^@/]*@)?([^/:]+)(?::\d+)?\/(.+)$/i.exec(text)
    || /^(?:[^@/\s:]+@)?([^/:\s]+\.[^/:\s]+):(?!\/\/)\/?(.+)$/.exec(text);
  if (!m) return null;
  const parts = m[2].replace(/\/+$/, '').replace(/\.git$/, '').split('/');
  if (parts.length < 2 || parts.some(p => !p || /\s/.test(p))) return null;
  // Both offer ssh over port 443 under another name.
  const host = m[1].toLowerCase().replace(/^ssh\.github\.com$/, 'github.com').replace(/^altssh\.gitlab\.com$/, 'gitlab.com');
  return { host, owner: parts.slice(0, -1).join('/'), repo: parts[parts.length - 1] };
}

/** Which software a host runs: what the settings say, else what its name says, else ''. */
function hostKind(host, configured = {}, enterprise = []) {
  const set = Object.entries(configured || {}).find(([name]) => name.toLowerCase() === host);
  if (set && ['github', 'gitlab'].includes(set[1])) return set[1];
  if (host === 'github.com' || host.endsWith('.ghe.com') || enterprise.includes(host)) return 'github';
  if (/(^|[.-])gitlab([.-]|$)/.test(host)) return 'gitlab';
  if (/(^|[.-])github([.-]|$)/.test(host)) return 'github';
  return '';
}

/** Where a host's API is. */
function apiOf(at) {
  if (at.kind === 'gitlab') return { rest: `https://${at.host}/api/v4`, graphql: `https://${at.host}/api/graphql` };
  if (at.host === 'github.com' || at.host.endsWith('.ghe.com')) return { rest: `https://api.${at.host}`, graphql: `https://api.${at.host}/graphql` };
  return { rest: `https://${at.host}/api/v3`, graphql: `https://${at.host}/api/graphql` };
}

/**
 * The hosts, ready to use. `token(at, interactive)` gives the access token for one host ('' when signed out),
 * `refused(at)` is told when a host no longer accepts it, and `log` takes a line of text.
 *
 * `at` is { kind, host, owner, repo }. A pull request carries its own as `pr.at`, so nothing is sent to a
 * host other than the one it came from.
 */
function createHosts({ token, refused = async () => {}, log = () => {} }) {
const where = x => x.at || (x.kind ? x : { ...GITHUB, owner: x.owner, repo: x.repo });

async function send(at, url, { method = 'GET', body, interactive = false } = {}) {
  const key = await token(at, interactive);
  if (!key) return null;
  const res = await fetch(url, {
    method,
    headers: { Authorization: `Bearer ${key}`, Accept: at.kind === 'github' ? 'application/vnd.github+json' : 'application/json', 'Content-Type': 'application/json', 'User-Agent': 'prflow-vscode' },
    body: body ? JSON.stringify(body) : undefined,
  });
  // GitLab also answers 401 for things you may not do, so check the token itself before giving up on it.
  if (res.status === 401) {
    const me = await fetch(`${apiOf(at).rest}/user`, { headers: { Authorization: `Bearer ${key}`, 'User-Agent': 'prflow-vscode' } }).catch(() => null);
    if (me && me.status === 401) await refused(at);
  }
  return res;
}

const words = e => (typeof e === 'string' ? e : JSON.stringify(e));
/** Call the REST API to change something. Returns { ok, status, data, error } and does not throw for an HTTP error. */
async function rest(x, method, route, body) {
  const at = where(x);
  const res = await send(at, apiOf(at).rest + route, { method, body, interactive: true });
  if (!res) return { ok: false, status: 0, data: {}, error: 'you are not signed in' };
  const data = await res.json().catch(() => ({}));
  const error = res.ok ? '' : (data.errors && data.errors[0] && (data.errors[0].message || data.errors[0])) || data.message || data.error || `${res.status} ${res.statusText}`;
  return { ok: res.ok, status: res.status, data, error: error && words(error) };
}
/** Read from the REST API; null when signed out or refused. */
async function read(x, route) {
  const at = where(x), res = await send(at, apiOf(at).rest + route);
  return res && res.ok ? res.json() : null;
}
/** Call the GraphQL API. Null when not signed in and not `interactive`; throws on an error. */
async function graphql(x, query, variables, interactive = false) {
  const at = where(x);
  const res = await send(at, apiOf(at).graphql, { method: 'POST', body: { query, variables }, interactive });
  if (!res) return null;
  if (!res.ok) throw new Error(`${at.host} returned ${res.status} ${res.statusText}`);
  const body = await res.json();
  if (body.errors && body.errors.length) throw new Error(body.errors[0].message);
  return body.data;
}

// ---- GitHub.

const PR_QUERY = `query($q: String!) {
  search(query: $q, type: ISSUE, first: 50) {
    nodes { ... on PullRequest {
      number title url isDraft baseRefName headRefName baseRefOid headRefOid body
      author { login }
      headRepository { nameWithOwner }
      reviewDecision
      latestReviews(first: 20) { nodes { state author { login } } }
      commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
    } }
  }
}`;

const DETAILS_QUERY = `query($owner: String!, $repo: String!, $number: Int!) {
  repository(owner: $owner, name: $repo) { pullRequest(number: $number) {
    id title body bodyHTML createdAt author { login } headRefOid reviewDecision changedFiles
    viewerLatestReview { submittedAt state commit { oid } }
    commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
    files(first: 100) { pageInfo { hasNextPage endCursor } nodes { path viewerViewedState } }
    comments(last: 40) { nodes { body bodyHTML createdAt url author { login } } }
    reviews(last: 40) { nodes { body bodyHTML state submittedAt url author { login } } }
    reviewThreads(first: 100) { nodes {
      id isResolved isOutdated viewerCanResolve viewerCanUnresolve path line startLine
      comments(first: 30) { nodes { databaseId body bodyHTML createdAt url author { login } } }
    } }
  } }
}`;
const FILES_QUERY = `query($owner: String!, $repo: String!, $number: Int!, $after: String) {
  repository(owner: $owner, name: $repo) { pullRequest(number: $number) {
    files(first: 100, after: $after) { pageInfo { hasNextPage endCursor } nodes { path viewerViewedState } }
  } }
}`;
// Asked apart from the details, so a failure here hides only these and not the whole state.
const CI_QUERY = `query($owner: String!, $repo: String!, $number: Int!) {
  repository(owner: $owner, name: $repo) { pullRequest(number: $number) {
    closingIssuesReferences(first: 5) { nodes { number title url state } }
    commits(last: 1) { nodes { commit { statusCheckRollup { contexts(first: 50) { nodes {
      ... on CheckRun { name conclusion detailsUrl annotations(first: 30) { nodes { path title message annotationLevel location { start { line } end { line } } } } }
      ... on StatusContext { context state targetUrl }
    } } } } } }
  } }
}`;
const FAILED = ['FAILURE', 'TIMED_OUT', 'STARTUP_FAILURE', 'ACTION_REQUIRED', 'ERROR'];
const HEAD_QUERY = `query($owner: String!, $repo: String!, $number: Int!) {
  repository(owner: $owner, name: $repo) { pullRequest(number: $number) { headRefOid } }
}`;
/** Failing checks, the problems they point at in the code, and the issues the pull request closes. */
async function githubChecks(pr) {
  const data = await graphql(pr, CI_QUERY, { owner: pr.owner, repo: pr.repo, number: pr.number });
  const p = data && data.repository && data.repository.pullRequest;
  if (!p) return null;
  const nodes = c => (c && c.nodes ? c.nodes.filter(Boolean) : []);
  const last = nodes(p.commits)[0], rollup = last && last.commit.statusCheckRollup;
  const runs = nodes(rollup && rollup.contexts);
  const problems = new Map();
  for (const r of runs) for (const a of nodes(r.annotations)) {
    // Job-level notes (exit codes, runner capacity) are filed under ".github" and say nothing about the code.
    if (a.path === '.github' || a.annotationLevel === 'NOTICE' || !a.location) continue;
    const line = a.location.start.line, key = `${a.path}:${line}:${a.message}`;
    // A test matrix reports the same problem once per job.
    const seen = problems.get(key);
    if (seen) { if (!seen.checks.includes(r.name)) seen.checks.push(r.name); continue; }
    problems.set(key, { path: a.path, line, level: a.annotationLevel === 'FAILURE' ? 'error' : 'warning', title: a.title || '', message: a.message || '', checks: [r.name], url: r.detailsUrl || '' });
  }
  return {
    failing: runs.filter(r => FAILED.includes(r.conclusion || r.state)).map(r => ({ name: r.name || r.context, url: r.detailsUrl || r.targetUrl || '' })),
    problems: [...problems.values()],
    issues: nodes(p.closingIssuesReferences).map(i => ({ number: i.number, title: i.title || '', url: i.url, state: i.state || '' })),
  };
}
/** Paths of the pull request's files you have marked Viewed on GitHub, or null when they cannot all be read. */
async function githubViewed(pr) {
  const out = [];
  let after = null;
  for (let page = 0; page < 10; page++) {
    const data = await graphql(pr, FILES_QUERY, { owner: pr.owner, repo: pr.repo, number: pr.number, after });
    const files = data && data.repository && data.repository.pullRequest && data.repository.pullRequest.files;
    if (!files) return null;
    out.push(...files.nodes.filter(f => f && f.viewerViewedState === 'VIEWED').map(f => f.path));
    if (!files.pageInfo.hasNextPage) return out;
    after = files.pageInfo.endCursor;
  }
  return null;
}

/**
 * Live state of a pull request: its head commit, checks, review decision, description,
 * conversations, your last review, and which files you have marked viewed.
 */
async function githubDetails(pr) {
  const vars = { owner: pr.owner, repo: pr.repo, number: pr.number };
  const [data, ci] = await Promise.all([graphql(pr, DETAILS_QUERY, vars), githubChecks(pr).catch(e => {
    log(`checks: ${e.message || e}`);
    return null;
  })]);
  const p = data && data.repository && data.repository.pullRequest;
  if (!p) return null;
  const login = a => (a ? a.login : 'unknown');
  const nodes = c => (c && c.nodes ? c.nodes.filter(Boolean) : []);
  const last = nodes(p.commits)[0];
  // Which files are marked viewed. A big pull request lists its files a page at a time.
  const files = nodes(p.files);
  let page = p.files && p.files.pageInfo, filesComplete = true;
  for (let i = 0; page && page.hasNextPage; i++) {
    if (i === 9) { filesComplete = false; break; }
    const more = await graphql(pr, FILES_QUERY, { ...vars, after: page.endCursor });
    const next = more && more.repository && more.repository.pullRequest && more.repository.pullRequest.files;
    if (!next) { filesComplete = false; break; }
    files.push(...nodes(next));
    page = next.pageInfo;
  }
  const discussion = [
    ...nodes(p.comments).map(c => ({ author: login(c.author), at: c.createdAt, body: c.body || '', html: c.bodyHTML || '', url: c.url })),
    // A review shows here for its verdict or its overall comment; its line comments are threads.
    ...nodes(p.reviews).filter(r => r.state !== 'PENDING' && (r.body || r.state === 'APPROVED' || r.state === 'CHANGES_REQUESTED'))
      .map(r => ({ author: login(r.author), at: r.submittedAt, body: r.body || '', html: r.bodyHTML || '', url: r.url, state: r.state })),
  ].sort((x, y) => String(x.at).localeCompare(String(y.at)));
  const mine = p.viewerLatestReview;
  return {
    id: p.id,
    headOid: p.headRefOid,
    decision: p.reviewDecision || '',
    checks: (last && last.commit.statusCheckRollup && last.commit.statusCheckRollup.state) || '',
    ci,
    description: { title: p.title || '', author: login(p.author), at: p.createdAt || '', body: p.body || '', html: p.bodyHTML || '' },
    discussion,
    lastReview: mine && mine.state !== 'PENDING' && mine.commit ? { oid: mine.commit.oid, at: mine.submittedAt || '', state: mine.state } : null,
    viewed: files.filter(f => f.viewerViewedState === 'VIEWED').map(f => f.path),
    filesTotal: p.changedFiles || files.length,
    filesComplete,
    threads: nodes(p.reviewThreads).filter(t => t.line && nodes(t.comments).length).map(t => ({
      id: t.id, path: t.path, line: t.line, startLine: t.startLine || 0, resolved: t.isResolved, outdated: t.isOutdated,
      canResolve: !!t.viewerCanResolve, canUnresolve: !!t.viewerCanUnresolve,
      url: t.comments.nodes[0].url, replyTo: t.comments.nodes[0].databaseId,
      comments: nodes(t.comments).map(c => ({ author: login(c.author), at: c.createdAt, body: c.body, html: c.bodyHTML || '' })),
    })),
  };
}


const githubLineComment = c => ({
  path: c.file, line: c.line, side: 'RIGHT', body: c.body,
  // A comment on several lines names the first one too.
  ...(c.startLine && c.startLine < c.line ? { start_line: c.startLine, start_side: 'RIGHT' } : {}),
});
const githubPull = pr => `/repos/${pr.owner}/${pr.repo}/pulls/${pr.number}`;
const GITHUB_FILTERS = { review: 'review-requested:@me', mine: 'author:@me', reviewed: 'reviewed-by:@me -author:@me', all: '' };

const github = {
  name: 'GitHub',
  mark: '#',
  /** Whether the host itself keeps "Viewed" marks that can be read and set. */
  syncsViewed: true,
  /** The ref a pull request's head can be fetched from, for one that comes from a fork. */
  headRef: number => `refs/pull/${number}/head`,
  /** Open pull requests: which is 'review', 'mine', 'reviewed', 'all' or { branch }. Null when signed out. */
  async list(at, which, interactive) {
    const filter = which.branch ? `head:${which.branch}` : GITHUB_FILTERS[which];
    const data = await graphql(at, PR_QUERY, { q: `repo:${at.owner}/${at.repo} is:pr is:open sort:updated-desc ${filter}`.trim() }, interactive);
    if (!data) return null;
    const prs = data.search.nodes.filter(n => n && n.number);
    // The head: filter matches by prefix, so keep exact branch matches only.
    return which.branch ? prs.filter(pr => pr.headRefName === which.branch) : prs;
  },
  async head(pr) {
    const data = await graphql(pr, HEAD_QUERY, { owner: pr.owner, repo: pr.repo, number: pr.number });
    const p = data && data.repository && data.repository.pullRequest;
    return p ? p.headRefOid : '';
  },
  details: githubDetails,
  viewed: githubViewed,
  /** The "Files changed" page at one line: a file is anchored by the SHA-256 of its path. */
  lineUrl: (pr, file, line) => `${pr.url}/files#diff-${crypto.createHash('sha256').update(file).digest('hex')}R${line}`,
  checksUrl: pr => `${pr.url}/checks`,
  async comment(pr, commit, c) {
    const res = await rest(pr, 'POST', `${githubPull(pr)}/comments`, { commit_id: commit || pr.headOid, ...githubLineComment(c) });
    return { ...res, url: res.data.html_url };
  },
  async review(pr, commit, event, body, comments) {
    const res = await rest(pr, 'POST', `${githubPull(pr)}/reviews`, { commit_id: commit || pr.headOid, event, body: body || '', comments: comments.map(githubLineComment) });
    return { ...res, url: res.data.html_url };
  },
  async reply(pr, to, body) {
    const res = await rest(pr, 'POST', `${githubPull(pr)}/comments/${Number(to)}/replies`, { body });
    return { ...res, url: res.data.html_url };
  },
  async discuss(pr, body) {
    const res = await rest(pr, 'POST', `/repos/${pr.owner}/${pr.repo}/issues/${pr.number}/comments`, { body });
    return { ...res, url: res.data.html_url };
  },
  async resolve(pr, id, resolved) {
    const name = resolved ? 'resolveReviewThread' : 'unresolveReviewThread';
    await graphql(pr, `mutation($id: ID!) { ${name}(input: { threadId: $id }) { thread { isResolved } } }`, { id: String(id) }, true);
  },
  async setViewed(pr, prId, file, viewed) {
    const name = viewed ? 'markFileAsViewed' : 'unmarkFileAsViewed';
    await graphql(pr, `mutation($id: ID!, $path: String!) { ${name}(input: { pullRequestId: $id, path: $path }) { clientMutationId } }`, { id: prId, path: file }, true);
  },
  /** Link template the repository has set up for an issue key prefix such as "ABC-", or ''. */
  async ticketTemplate(at, prefix) {
    const links = await read(at, `/repos/${at.owner}/${at.repo}/autolinks`);
    const hit = Array.isArray(links) && links.find(l => l.key_prefix === prefix);
    return hit ? hit.url_template : '';
  },
};

// ---- GitLab. Merge requests are given the same shape as GitHub's pull requests, so the rest need not care.

const LAB_LIST = `query($path: ID!, $author: String, $reviewer: String, $branches: [String!]) {
  project(fullPath: $path) { mergeRequests(state: opened, sort: UPDATED_DESC, first: 50, authorUsername: $author, reviewerUsername: $reviewer, sourceBranches: $branches) { nodes {
    iid title webUrl draft sourceBranch targetBranch diffHeadSha description
    author { username } sourceProject { fullPath }
    approvedBy { nodes { username } }
    reviewers { nodes { username mergeRequestInteraction { reviewState } } }
    headPipeline { status }
  } } }
}`;
const LAB_DETAILS = `query($path: ID!, $iid: String!) {
  currentUser { username }
  project(fullPath: $path) { mergeRequest(iid: $iid) {
    id title description descriptionHtml createdAt webUrl diffHeadSha
    author { username }
    approvedBy { nodes { username } }
    reviewers { nodes { username mergeRequestInteraction { reviewState } } }
    headPipeline { status }
  } }
}`;
// Asked apart from the details, so a failure here hides only the checks.
const LAB_JOBS = `query($path: ID!, $iid: String!) {
  project(fullPath: $path) { mergeRequest(iid: $iid) { headPipeline { jobs(statuses: [FAILED], first: 50) { nodes { name webPath allowFailure } } } } }
}`;
const LAB_TALK = `query($path: ID!, $iid: String!, $after: String) {
  project(fullPath: $path) { mergeRequest(iid: $iid) { discussions(first: 40, after: $after) { pageInfo { hasNextPage endCursor } nodes {
    id resolvable resolved
    notes(first: 40) { nodes {
      body bodyHtml system createdAt url author { username } userPermissions { resolveNote }
      position { newPath newLine diffRefs { headSha } }
    } }
  } } } }
}`;
const LAB_HEAD = `query($path: ID!, $iid: String!) { project(fullPath: $path) { mergeRequest(iid: $iid) { diffHeadSha } } }`;
const LAB_CHECKS = { SUCCESS: 'SUCCESS', FAILED: 'FAILURE', CANCELED: 'FAILURE', CANCELING: 'PENDING', SKIPPED: '', MANUAL: '' };
const labChecks = p => (p && p.status ? (p.status in LAB_CHECKS ? LAB_CHECKS[p.status] : 'PENDING') : '');
const labPath = x => `${x.owner}/${x.repo}`;
const labProject = x => `/projects/${encodeURIComponent(labPath(x))}`;
const labMr = pr => `${labProject(pr)}/merge_requests/${pr.number}`;
const labNodes = c => (c && c.nodes ? c.nodes.filter(Boolean) : []);
const labUser = a => (a ? a.username : 'unknown');
/** Reviewers' verdicts as GitHub words them. A merge request nobody needs to approve counts as approved in GitLab, so go by who did. */
function labVerdicts(mr) {
  const asked = labNodes(mr.reviewers).filter(r => r.mergeRequestInteraction && r.mergeRequestInteraction.reviewState === 'REQUESTED_CHANGES');
  return [
    ...labNodes(mr.approvedBy).map(u => ({ state: 'APPROVED', author: { login: u.username } })),
    ...asked.map(u => ({ state: 'CHANGES_REQUESTED', author: { login: u.username } })),
  ];
}
const labDecision = mr => {
  const states = labVerdicts(mr).map(v => v.state);
  return states.includes('CHANGES_REQUESTED') ? 'CHANGES_REQUESTED' : states.includes('APPROVED') ? 'APPROVED' : 'REVIEW_REQUIRED';
};
/** GitLab's HTML has links relative to its own site, and images that wait for a script to load them. */
const labHtml = (at, html) => String(html || '')
  .replace(/<img\b[^>]*>/g, tag => { const real = /\sdata-src="([^"]*)"/.exec(tag); return real ? tag.replace(/\ssrc="[^"]*"/, ` src="${real[1].replace(/\$/g, '$$$$')}"`) : tag; })
  .replace(/(\s(?:href|src)=")\/(?!\/)/g, `$1https://${at.host}/`);

const labNames = new Map();
/** Your user name on a GitLab host, or '' when signed out. */
async function labMe(at, interactive) {
  const key = await token(at, interactive);
  if (!key) return '';
  const id = `${at.host} ${key}`;
  if (!labNames.has(id)) {
    const data = await graphql(at, '{ currentUser { username } }', {}, interactive);
    if (!data || !data.currentUser) return '';
    labNames.set(id, data.currentUser.username);
  }
  return labNames.get(id);
}

/** Every conversation on the merge request, a page at a time. */
async function labTalk(pr) {
  const out = [];
  let after = null;
  for (let page = 0; page < 10; page++) {
    const data = await graphql(pr, LAB_TALK, { path: labPath(pr), iid: String(pr.number), after });
    const d = data && data.project && data.project.mergeRequest && data.project.mergeRequest.discussions;
    if (!d) break;
    out.push(...labNodes(d));
    if (!d.pageInfo.hasNextPage) break;
    after = d.pageInfo.endCursor;
  }
  return out;
}

async function labDetails(pr) {
  const at = where(pr), vars = { path: labPath(pr), iid: String(pr.number) };
  const quiet = (what, p) => p.catch(e => { log(`${what}: ${e.message || e}`); return null; });
  const [data, talk, jobs, closes] = await Promise.all([
    graphql(pr, LAB_DETAILS, vars), labTalk(pr), quiet('checks', graphql(pr, LAB_JOBS, vars)), quiet('linked issues', read(pr, `${labMr(pr)}/closes_issues`)),
  ]);
  const mr = data && data.project && data.project.mergeRequest;
  if (!mr) return null;
  const me = data.currentUser ? data.currentUser.username : '';
  const note = n => ({ author: labUser(n.author), at: n.createdAt, body: n.body || '', html: labHtml(at, n.bodyHtml), url: n.url });
  // Approvals and requests for changes are only recorded as system notes.
  const verdict = n => (!n.system ? '' : /^approved this merge request/.test(n.body) ? 'APPROVED' : /^requested changes/.test(n.body) ? 'CHANGES_REQUESTED' : '');
  const all = talk.map(d => ({ ...d, notes: labNodes(d.notes) })).filter(d => d.notes.length);
  const onLine = d => d.notes[0].position && d.notes[0].position.newLine;
  const discussion = all.filter(d => !d.notes[0].position).flatMap(d => d.notes)
    .filter(n => !n.system || verdict(n))
    .map(n => (n.system ? { author: labUser(n.author), at: n.createdAt, body: '', html: '', url: n.url, state: verdict(n) } : note(n)))
    .sort((x, y) => String(x.at).localeCompare(String(y.at)));
  // GitLab does not say which commit you reviewed, so take the version that was latest at your last verdict or line comment.
  const mine = me ? all.flatMap(d => d.notes).filter(n => labUser(n.author) === me && (verdict(n) || (n.position && !n.system)))
    .sort((x, y) => String(x.createdAt).localeCompare(String(y.createdAt))).pop() : null;
  let lastReview = null;
  if (mine) {
    const versions = await quiet('versions', read(pr, `${labMr(pr)}/versions?per_page=100`));
    const seen = (versions || []).filter(v => Date.parse(v.created_at) <= Date.parse(mine.createdAt)).sort((x, y) => Date.parse(x.created_at) - Date.parse(y.created_at)).pop();
    if (seen) lastReview = { oid: seen.head_commit_sha, at: mine.createdAt, state: verdict(mine) || 'COMMENTED' };
  }
  const pipeline = jobs && jobs.project && jobs.project.mergeRequest && jobs.project.mergeRequest.headPipeline;
  return {
    id: mr.id,
    headOid: mr.diffHeadSha,
    decision: labDecision(mr),
    checks: labChecks(mr.headPipeline),
    // GitLab's failed jobs say which job failed, not which line.
    ci: {
      failing: labNodes(pipeline && pipeline.jobs).filter(j => !j.allowFailure).map(j => ({ name: j.name, url: j.webPath ? `https://${at.host}${j.webPath}` : '' })),
      problems: [],
      issues: (Array.isArray(closes) ? closes : []).map(i => ({ number: i.iid, title: i.title || '', url: i.web_url, state: i.state === 'opened' ? 'OPEN' : 'CLOSED' })),
    },
    description: { title: mr.title || '', author: labUser(mr.author), at: mr.createdAt || '', body: mr.description || '', html: labHtml(at, mr.descriptionHtml) },
    discussion,
    lastReview,
    viewed: [],
    filesTotal: 0,
    filesComplete: false,
    threads: all.filter(onLine).map(d => {
      const first = d.notes[0], id = d.id.split('/').pop();
      const may = !!(d.resolvable && first.userPermissions && first.userPermissions.resolveNote);
      return {
        id, replyTo: id, path: first.position.newPath, line: first.position.newLine, startLine: 0, resolved: !!d.resolved,
        // A thread whose code is unchanged is moved along to the newest version; one left behind is about older code.
        outdated: !!(first.position.diffRefs && first.position.diffRefs.headSha !== mr.diffHeadSha),
        canResolve: may, canUnresolve: may, url: first.url,
        comments: d.notes.filter(n => !n.system).map(n => { const { url, ...c } = note(n); return c; }),
      };
    }),
  };
}

/** What to write for a comment that covers several lines: GitLab hangs it on the last one. */
function labBody(c) {
  const above = c.startLine && c.startLine < c.line ? c.line - c.startLine : 0;
  const block = /^([ \t]*)```suggestion[ \t]*$/gm;
  if (block.test(c.body)) return c.body.replace(block, `$1\`\`\`suggestion:-${above}+0`);
  return above ? `Lines ${c.startLine} to ${c.line}:\n\n${c.body}` : c.body;
}
/** Makes line positions for the newest version, or gives the reason it cannot. */
async function labPosition(pr, commit) {
  if (commit) return { error: 'on GitLab, comments go on the whole merge request. Choose "All commits" in the bar at the top first' };
  const mr = await rest(pr, 'GET', labMr(pr));
  if (!mr.ok) return { error: mr.error };
  const refs = mr.data.diff_refs;
  if (!refs || refs.head_sha !== pr.headOid) return { error: 'the merge request has new commits since this report was made. Reload it first' };
  return { of: c => ({ position_type: 'text', base_sha: refs.base_sha, start_sha: refs.start_sha, head_sha: refs.head_sha, new_path: c.file, old_path: c.oldPath || c.file, new_line: c.line }) };
}

const gitlab = {
  name: 'GitLab',
  mark: '!',
  // GitLab keeps its Viewed boxes in the browser, out of reach.
  syncsViewed: false,
  headRef: number => `refs/merge-requests/${number}/head`,
  async list(at, which, interactive) {
    const me = await labMe(at, interactive);
    if (!me) return null;
    const vars = { path: labPath(at) };
    if (which === 'mine') vars.author = me;
    else if (which === 'review' || which === 'reviewed') vars.reviewer = me;
    else if (which.branch) vars.branches = [which.branch];
    const data = await graphql(at, LAB_LIST, vars, interactive);
    if (!data) return null;
    if (!data.project) throw new Error(`${labPath(at)} was not found on ${at.host}, or your token cannot read it`);
    const waiting = mr => {
      const r = labNodes(mr.reviewers).find(u => u.username === me), state = r && r.mergeRequestInteraction && r.mergeRequestInteraction.reviewState;
      return !state || state === 'UNREVIEWED' || state === 'REVIEW_STARTED' || state === 'UNAPPROVED';
    };
    return labNodes(data.project.mergeRequests)
      .filter(mr => (which === 'review' ? waiting(mr) : which === 'reviewed' ? !waiting(mr) && labUser(mr.author) !== me : true))
      .map(mr => ({
        number: Number(mr.iid), title: mr.title, url: mr.webUrl, isDraft: mr.draft, body: mr.description || '',
        // The target branch's commit is not given, so it is fetched each time.
        baseRefName: mr.targetBranch, headRefName: mr.sourceBranch, baseRefOid: '', headRefOid: mr.diffHeadSha,
        author: { login: labUser(mr.author) },
        headRepository: mr.sourceProject ? { nameWithOwner: mr.sourceProject.fullPath } : null,
        reviewDecision: labDecision(mr),
        latestReviews: { nodes: labVerdicts(mr) },
        commits: { nodes: [{ commit: { statusCheckRollup: { state: labChecks(mr.headPipeline) } } }] },
      }));
  },
  async head(pr) {
    const data = await graphql(pr, LAB_HEAD, { path: labPath(pr), iid: String(pr.number) });
    const mr = data && data.project && data.project.mergeRequest;
    return mr ? mr.diffHeadSha : '';
  },
  details: labDetails,
  viewed: async () => null,
  lineUrl: (pr, file) => `${pr.url}/diffs#${crypto.createHash('sha1').update(file).digest('hex')}`,
  checksUrl: pr => `${pr.url}/pipelines`,
  async comment(pr, commit, c) {
    const position = await labPosition(pr, commit);
    if (position.error) return { ok: false, error: position.error };
    const res = await rest(pr, 'POST', `${labMr(pr)}/discussions`, { body: labBody(c), position: position.of(c) });
    const first = res.ok && res.data.notes && res.data.notes[0];
    return { ...res, url: first ? `${pr.url}#note_${first.id}` : '' };
  },
  /**
   * GitLab has no single call for a review. Comments are saved as drafts, which only you can see, then the verdict
   * is given, then the drafts are published together. Until the last step a failure can be undone.
   */
  async review(pr, commit, event, body, comments) {
    const drafts = `${labMr(pr)}/draft_notes`, made = [];
    const undo = async error => {
      const left = [];
      for (const id of made) if (!(await rest(pr, 'DELETE', `${drafts}/${id}`)).ok) left.push(id);
      return { ok: false, error: left.length ? `${error}. ${left.length} of your comments are left as drafts on the merge request` : error };
    };
    const mr = await rest(pr, 'GET', labMr(pr));
    if (!mr.ok) return { ok: false, error: mr.error };
    if (mr.data.sha !== pr.headOid) return { ok: false, error: 'the merge request has new commits since this report was made. Reload it first' };
    if (body || comments.length) {
      // Publishing sends every draft you have, so ones written in the browser would go out too.
      const waiting = await rest(pr, 'GET', drafts);
      if (!waiting.ok) return { ok: false, error: waiting.error };
      if (Array.isArray(waiting.data) && waiting.data.length) {
        return { ok: false, error: `you already have ${waiting.data.length} unpublished comment${waiting.data.length === 1 ? '' : 's'} on this merge request in GitLab, which would be published too. Submit or delete them there first` };
      }
      const position = comments.length ? await labPosition(pr, commit) : null;
      if (position && position.error) return { ok: false, error: position.error };
      for (const draft of [...comments.map(c => ({ note: labBody(c), position: position.of(c) })), ...(body ? [{ note: body }] : [])]) {
        const res = await rest(pr, 'POST', drafts, draft);
        if (!res.ok) return undo(res.error);
        made.push(res.data.id);
      }
    }
    if (event === 'APPROVE') {
      const now = await rest(pr, 'GET', `${labMr(pr)}/approvals`);
      const me = await labMe(where(pr), true);
      const already = now.ok && (now.data.approved_by || []).some(a => a.user && a.user.username === me);
      const res = already ? { ok: true } : await rest(pr, 'POST', `${labMr(pr)}/approve`, { sha: pr.headOid });
      if (!res.ok) return undo(res.error);
    } else if (event === 'REQUEST_CHANGES') {
      try {
        const data = await graphql(pr, 'mutation($path: ID!, $iid: String!) { mergeRequestRequestChanges(input: { projectPath: $path, iid: $iid }) { errors } }', { path: labPath(pr), iid: String(pr.number) }, true);
        const errors = (data && data.mergeRequestRequestChanges && data.mergeRequestRequestChanges.errors) || [];
        if (!data || errors.length) return undo(errors[0] || 'you are not signed in');
      } catch (e) {
        return undo(e.message || String(e));
      }
    }
    if (made.length) {
      const res = await rest(pr, 'POST', `${drafts}/bulk_publish`, event === 'REQUEST_CHANGES' ? { reviewer_state: 'requested_changes' } : undefined);
      if (!res.ok) {
        const verdict = { APPROVE: 'You approved the merge request, but your', REQUEST_CHANGES: 'Changes were requested, but your', COMMENT: 'Your' }[event];
        return { ok: false, error: `${res.error}. ${verdict} comments are still drafts on it; publish them in GitLab` };
      }
    }
    return { ok: true, url: pr.url };
  },
  async reply(pr, to, body) {
    const res = await rest(pr, 'POST', `${labMr(pr)}/discussions/${encodeURIComponent(to)}/notes`, { body });
    return { ...res, url: res.ok ? `${pr.url}#note_${res.data.id}` : '' };
  },
  async discuss(pr, body) {
    const res = await rest(pr, 'POST', `${labMr(pr)}/notes`, { body });
    return { ...res, url: res.ok ? `${pr.url}#note_${res.data.id}` : '' };
  },
  async resolve(pr, id, resolved) {
    const res = await rest(pr, 'PUT', `${labMr(pr)}/discussions/${encodeURIComponent(id)}?resolved=${!!resolved}`);
    if (!res.ok) throw new Error(res.error);
  },
  async setViewed() {
    throw new Error('GitLab keeps its Viewed marks in your browser');
  },
  ticketTemplate: async () => '',
};

const kinds = { github, gitlab };
/** The host a pull request or repository belongs to. */
return x => kinds[where(x).kind];
}

module.exports = { createHosts, parseRemote, hostKind, apiOf };
