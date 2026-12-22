// Run with: node --test vscode/test/
const test = require('node:test');
const assert = require('node:assert');
const { createHosts, parseRemote, hostKind, apiOf } = require('../hosts');

/** Stand in for the network. `answer(method, url, body)` returns the JSON to give, or { status, json }. */
function fake(answer) {
  const calls = [];
  global.fetch = async (url, o = {}) => {
    const body = o.body ? JSON.parse(o.body) : undefined;
    calls.push({ method: o.method || 'GET', url: String(url), body, auth: o.headers.Authorization });
    const a = answer(o.method || 'GET', String(url), body) ?? {};
    const status = a.status || 200;
    return { ok: status < 300, status, statusText: '', json: async () => ('json' in a ? a.json : a) };
  };
  return calls;
}
const lab = { kind: 'gitlab', host: 'git.example.com', owner: 'group/sub', repo: 'app' };
const labPr = { at: lab, owner: lab.owner, repo: lab.repo, number: 5, url: 'https://git.example.com/group/sub/app/-/merge_requests/5', headOid: 'HEAD1' };
const hubPr = { at: { kind: 'github', host: 'github.com', owner: 'o', repo: 'r' }, owner: 'o', repo: 'r', number: 7, url: 'https://github.com/o/r/pull/7', headOid: 'HEAD1' };
const hosts = (over = {}) => createHosts({ token: async at => `token-for-${at.host}`, ...over });
const REFS = { base_sha: 'B', start_sha: 'S', head_sha: 'HEAD1' };
const comment = { file: 'new.ts', oldPath: 'old.ts', line: 9, startLine: 9, body: 'hm' };

test('remotes', () => {
  const is = (url, host, owner, repo) => assert.deepEqual(parseRemote(url), { host, owner, repo }, url);
  is('git@github.com:o/r.git', 'github.com', 'o', 'r');
  is('https://github.com/o/r', 'github.com', 'o', 'r');
  is('https://user:secret@github.com/o/r.git/', 'github.com', 'o', 'r');
  is('ssh://git@ssh.github.com:443/o/r.git', 'github.com', 'o', 'r');
  is('git@gitlab.com:group/sub/app.git', 'gitlab.com', 'group/sub', 'app');
  is('ssh://git@git.example.com:2222/group/app.git', 'git.example.com', 'group', 'app');
  is('https://git.example.com:8443/group/app.git', 'git.example.com:8443', 'group', 'app');
  for (const bad of ['/srv/git/r.git', '../r', 'file:///srv/r', 'C:\\code\\r', '']) assert.equal(parseRemote(bad), null, bad);
});

test('which software a host runs, and where its API is', () => {
  assert.equal(hostKind('github.com'), 'github');
  assert.equal(hostKind('acme.ghe.com'), 'github');
  assert.equal(hostKind('gitlab.acme.com'), 'gitlab');
  assert.equal(hostKind('code.acme.com'), '');
  assert.equal(hostKind('code.acme.com', {}, ['code.acme.com']), 'github');
  assert.equal(hostKind('code.acme.com', { 'Code.acme.com': 'gitlab' }), 'gitlab');
  assert.equal(hostKind('notgithub.example'), '');
  assert.equal(apiOf({ kind: 'github', host: 'github.com' }).rest, 'https://api.github.com');
  assert.equal(apiOf({ kind: 'github', host: 'acme.ghe.com' }).graphql, 'https://api.acme.ghe.com/graphql');
  assert.equal(apiOf({ kind: 'github', host: 'github.acme.com' }).rest, 'https://github.acme.com/api/v3');
  assert.equal(apiOf({ kind: 'github', host: 'github.acme.com' }).graphql, 'https://github.acme.com/api/graphql');
});

test('a token only goes to the host it is for', async () => {
  const calls = fake(() => ({ id: 1 }));
  const hostFor = hosts();
  await hostFor(hubPr).discuss(hubPr, 'x');
  await hostFor(labPr).discuss(labPr, 'x');
  for (const c of calls) assert.equal(c.auth, `Bearer token-for-${new URL(c.url).host.replace('api.', '')}`);
});

test('a refused token is forgotten, but not when only the action was refused', async () => {
  let gone = 0, tokenOk = true;
  fake((m, url) => (url.endsWith('/user') ? { status: tokenOk ? 200 : 401 } : { status: 401, json: { message: 'no' } }));
  const hostFor = hosts({ refused: async () => { gone++; } });
  assert.equal((await hostFor(labPr).discuss(labPr, 'x')).ok, false);
  assert.equal(gone, 0);
  tokenOk = false;
  await hostFor(labPr).discuss(labPr, 'x');
  assert.equal(gone, 1);
});

test('GitHub comments and reviews are sent as before', async () => {
  const calls = fake(() => ({ html_url: 'https://x' }));
  const hostFor = hosts();
  await hostFor(hubPr).comment(hubPr, '', { ...comment, startLine: 7 });
  assert.deepEqual(calls[0].body, { commit_id: 'HEAD1', path: 'new.ts', line: 9, side: 'RIGHT', body: 'hm', start_line: 7, start_side: 'RIGHT' });
  await hostFor(hubPr).review(hubPr, '', 'APPROVE', 'ok', [comment]);
  assert.equal(calls[1].url, 'https://api.github.com/repos/o/r/pulls/7/reviews');
  assert.deepEqual(calls[1].body, { commit_id: 'HEAD1', event: 'APPROVE', body: 'ok', comments: [{ path: 'new.ts', line: 9, side: 'RIGHT', body: 'hm' }] });
});

test('a GitLab comment names the versions, the old path, and the lines it covers', async () => {
  const calls = fake((m, url) => (m === 'GET' ? { sha: 'HEAD1', diff_refs: REFS } : { notes: [{ id: 3 }] }));
  const h = hosts()(labPr);
  const res = await h.comment(labPr, '', { ...comment, startLine: 7, body: 'see:\n```suggestion\na\n```\n' });
  assert.equal(res.url, `${labPr.url}#note_3`);
  assert.equal(calls[1].url, 'https://git.example.com/api/v4/projects/group%2Fsub%2Fapp/merge_requests/5/discussions');
  assert.deepEqual(calls[1].body, { body: 'see:\n```suggestion:-2+0\na\n```\n', position: { position_type: 'text', ...REFS, new_path: 'new.ts', old_path: 'old.ts', new_line: 9 } });
  await h.comment(labPr, '', { ...comment, startLine: 7 });
  assert.equal(calls[3].body.body, 'Lines 7 to 9:\n\nhm');
});

test('nothing is posted to GitLab when the merge request has moved on, or for a single commit', async () => {
  const calls = fake(() => ({ sha: 'HEAD2', diff_refs: { ...REFS, head_sha: 'HEAD2' } }));
  const h = hosts()(labPr);
  assert.match((await h.comment(labPr, '', comment)).error, /new commits/);
  assert.match((await h.comment(labPr, 'abc', comment)).error, /All commits/);
  assert.match((await h.review(labPr, '', 'APPROVE', '', [])).error, /new commits/);
  assert.ok(calls.every(c => c.method === 'GET'));
});

/** A GitLab that takes drafts, with some step failing. */
function reviewing({ fail = '', drafts = [], approved = [] } = {}) {
  let id = 0;
  return fake((m, url, body) => {
    if (url.endsWith('/graphql')) return /mutation/.test(body.query) ? { data: { mergeRequestRequestChanges: { errors: fail === 'verdict' ? ['no'] : [] } } } : { data: { currentUser: { username: 'me' } } };
    if (m === 'GET' && url.endsWith('/draft_notes')) return { json: drafts };
    if (m === 'GET' && url.endsWith('/approvals')) return { approved_by: approved.map(username => ({ user: { username } })) };
    if (m === 'GET') return { sha: 'HEAD1', diff_refs: REFS };
    if (m === 'POST' && url.endsWith('/draft_notes')) return ++id === 2 && fail === 'draft' ? { status: 400, json: { message: 'bad line' } } : { id };
    if (url.endsWith('/approve') && fail === 'verdict') return { status: 401, json: { message: '401 Unauthorized' } };
    if (url.endsWith('/bulk_publish') && fail === 'publish') return { status: 500, json: { message: 'oops' } };
    return {};
  });
}
const steps = calls => calls.filter(c => c.method !== 'GET' && !(c.body && /currentUser/.test(c.body.query))).map(c => `${c.method} ${c.url.split('/').slice(c.method === 'DELETE' ? -2 : -1).join('/')}`);

test('a GitLab review: drafts, verdict, then publish', async () => {
  const calls = reviewing();
  assert.deepEqual(await hosts()(labPr).review(labPr, '', 'APPROVE', 'nice', [comment]), { ok: true, url: labPr.url });
  assert.deepEqual(steps(calls), ['POST draft_notes', 'POST draft_notes', 'POST approve', 'POST bulk_publish']);
  assert.deepEqual(calls.find(c => c.url.endsWith('/approve')).body, { sha: 'HEAD1' });
});

test('a GitLab review that fails before publishing takes its drafts back', async () => {
  for (const [fail, event] of [['draft', 'COMMENT'], ['verdict', 'APPROVE'], ['verdict', 'REQUEST_CHANGES']]) {
    const calls = reviewing({ fail });
    const res = await hosts()(labPr).review(labPr, '', event, 'why', [comment]);
    assert.equal(res.ok, false);
    const made = steps(calls).filter(s => s === 'POST draft_notes').length - (fail === 'draft' ? 1 : 0);
    assert.equal(steps(calls).filter(s => s.startsWith('DELETE')).length, made, `${fail} ${event}`);
    assert.ok(!steps(calls).includes('POST bulk_publish'));
  }
});

test('a GitLab review says what did happen when publishing fails', async () => {
  reviewing({ fail: 'publish' });
  assert.match((await hosts()(labPr).review(labPr, '', 'APPROVE', 'x', [])).error, /You approved.*still drafts/);
});

test('drafts written in the browser are not published by a GitLab review', async () => {
  const calls = reviewing({ drafts: [{ id: 9 }] });
  assert.match((await hosts()(labPr).review(labPr, '', 'COMMENT', 'x', [])).error, /already have 1 unpublished comment /);
  assert.deepEqual(steps(calls), []);
});

test('approving twice on GitLab is not an error', async () => {
  const calls = reviewing({ approved: ['me'] });
  assert.equal((await hosts()(labPr).review(labPr, '', 'APPROVE', '', [])).ok, true);
  assert.deepEqual(steps(calls), []);
});

test('GitLab merge requests are sorted by whether you have reviewed them', async () => {
  const mr = (iid, reviewState, author = 'them') => ({ iid: String(iid), title: 't', webUrl: 'u', draft: false, sourceBranch: 'b', targetBranch: 'main', diffHeadSha: 'h', author: { username: author }, sourceProject: { fullPath: 'group/sub/app' },
    approvedBy: { nodes: reviewState === 'APPROVED' ? [{ username: 'me' }] : [] }, reviewers: { nodes: [{ username: 'me', mergeRequestInteraction: { reviewState } }] }, headPipeline: { status: 'RUNNING' } });
  fake((m, url, body) => (/currentUser/.test(body.query) ? { data: { currentUser: { username: 'me' } } } : { data: { project: { mergeRequests: { nodes: [mr(1, 'UNREVIEWED'), mr(2, 'APPROVED'), mr(3, 'REQUESTED_CHANGES')] } } } }));
  const h = hosts()(lab);
  assert.deepEqual((await h.list(lab, 'review', false)).map(p => p.number), [1]);
  const done = await h.list(lab, 'reviewed', false);
  assert.deepEqual(done.map(p => [p.number, p.reviewDecision]), [[2, 'APPROVED'], [3, 'CHANGES_REQUESTED']]);
  assert.equal(done[0].commits.nodes[0].commit.statusCheckRollup.state, 'PENDING');
});

test('signed out: lists give null and nothing is sent', async () => {
  const calls = fake(() => ({}));
  const hostFor = hosts({ token: async () => '' });
  assert.equal(await hostFor(lab).list(lab, 'mine', false), null);
  assert.equal(await hostFor(hubPr).list(hubPr.at, 'mine', false), null);
  assert.equal((await hostFor(labPr).discuss(labPr, 'x')).ok, false);
  assert.equal(calls.length, 0);
});
