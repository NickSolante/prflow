// PR Flow: run prflow for a pull request and show the interactive report in a panel.
const vscode = require('vscode');
const cp = require('child_process');
const crypto = require('crypto');
const fs = require('fs');
const os = require('os');
const path = require('path');

let extensionUri = null;
/** Open report panels, most recently used last. */
const reports = [];
let workspaceState = null;
let log = null;

/** Time a step and write it to the "PR Flow" output channel. */
async function timed(label, fn) {
  const start = Date.now();
  try {
    return await fn();
  } finally {
    if (log) log.appendLine(`${new Date().toLocaleTimeString()}  ${label}: ${Date.now() - start} ms`);
  }
}

function run(cmd, args, cwd, onStderr) {
  return new Promise((resolve, reject) => {
    cp.execFile(cmd, args, { cwd, maxBuffer: 256 * 1024 * 1024 }, (err, stdout, stderr) => {
      if (err) {
        const e = new Error((stderr || err.message || '').trim());
        e.code = err.code;
        reject(e);
      } else {
        if (onStderr && stderr) onStderr(stderr);
        resolve(stdout);
      }
    });
  });
}

/** owner/repo from a GitHub remote URL (ssh or https), or null. */
function parseRemote(url) {
  const m = /github\.com[:/]+([^/\s]+)\/([^/\s]+?)(?:\.git)?\/?$/.exec(String(url).trim());
  return m ? { owner: m[1], repo: m[2] } : null;
}

function expandHome(p) {
  return p.startsWith('~') ? path.join(os.homedir(), p.slice(1)) : p;
}

/**
 * Where to find prflow: the configured path, then a copy bundled with the extension for this
 * platform, then ~/.cargo/bin (VS Code started from the Dock does not see the shell PATH), then the PATH.
 */
function prflowPath() {
  const configured = vscode.workspace.getConfiguration('prflow').get('path', '').trim();
  if (configured) return expandHome(configured);
  const exe = process.platform === 'win32' ? '.exe' : '';
  if (extensionUri) {
    const bundled = path.join(extensionUri.fsPath, 'bin', `prflow-${process.platform}-${process.arch}${exe}`);
    if (fs.existsSync(bundled)) {
      // Installing from a .vsix does not always keep the executable bit.
      try {
        fs.chmodSync(bundled, 0o755);
      } catch { /* run it anyway; the error will say why if it cannot */ }
      return bundled;
    }
  }
  const cargo = path.join(os.homedir(), '.cargo', 'bin', `prflow${exe}`);
  return fs.existsSync(cargo) ? cargo : 'prflow';
}

async function repoRoot() {
  const active = vscode.window.activeTextEditor && vscode.workspace.getWorkspaceFolder(vscode.window.activeTextEditor.document.uri);
  const folder = active || (vscode.workspace.workspaceFolders || [])[0];
  if (!folder) throw new Error('Open a folder that is a git repository first.');
  return (await run('git', ['rev-parse', '--show-toplevel'], folder.uri.fsPath)).trim();
}

async function githubRepo(root) {
  const url = await run('git', ['remote', 'get-url', 'origin'], root);
  const parsed = parseRemote(url);
  if (!parsed) throw new Error(`The origin remote (${url.trim()}) is not a GitHub repository.`);
  return parsed;
}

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

/** `filter` is extra GitHub search syntax, e.g. "review-requested:@me". Null when not signed in and not interactive. */
async function fetchPrs(owner, repo, filter, interactive = true) {
  const session = await vscode.authentication.getSession('github', ['repo'], interactive ? { createIfNone: true } : { silent: true });
  if (!session) return null;
  const q = `repo:${owner}/${repo} is:pr is:open sort:updated-desc ${filter}`.trim();
  const res = await fetch('https://api.github.com/graphql', {
    method: 'POST',
    headers: { Authorization: `Bearer ${session.accessToken}`, 'Content-Type': 'application/json', 'User-Agent': 'prflow-vscode' },
    body: JSON.stringify({ query: PR_QUERY, variables: { q } }),
  });
  if (!res.ok) throw new Error(`GitHub returned ${res.status} ${res.statusText}`);
  const body = await res.json();
  if (body.errors && body.errors.length) throw new Error(body.errors[0].message);
  return body.data.search.nodes.filter(n => n && n.number);
}

async function pickPr(owner, repo) {
  let onlyMine = true;
  for (;;) {
    const prs = await vscode.window.withProgress(
      { location: vscode.ProgressLocation.Window, title: 'PR Flow: loading pull requests' },
      () => fetchPrs(owner, repo, onlyMine ? 'review-requested:@me' : ''));
    const items = prs.map(pr => ({
      label: `#${pr.number} ${pr.title}`,
      description: `${pr.headRefName} → ${pr.baseRefName}`,
      detail: `${pr.author ? pr.author.login : 'unknown'}${pr.isDraft ? ' · draft' : ''}`,
      pr,
    }));
    if (onlyMine) {
      items.push({ label: '', kind: vscode.QuickPickItemKind.Separator });
      items.push({ label: '$(list-unordered) Show all open pull requests', all: true });
    }
    const picked = await vscode.window.showQuickPick(items, {
      placeHolder: onlyMine
        ? (prs.length ? 'Pull requests awaiting your review' : 'No pull requests are awaiting your review in this repository')
        : 'All open pull requests',
      matchOnDescription: true,
    });
    if (!picked) return null;
    if (picked.all) { onlyMine = false; continue; }
    return picked.pr;
  }
}

/** Dropdown of branches to compare against, with the suggested one first. */
async function pickBase(root, suggested, suggestedNote) {
  const out = await run('git', ['for-each-ref', '--sort=-committerdate', '--format=%(refname:short)', 'refs/remotes/origin'], root);
  const branches = out.split('\n').map(s => s.trim()).filter(b => b && b !== 'origin' && b !== 'origin/HEAD' && b !== suggested);
  const items = [];
  if (suggested) items.push({ label: suggested, description: suggestedNote });
  items.push(...branches.map(b => ({ label: b })));
  const picked = await vscode.window.showQuickPick(items, { placeHolder: 'Compare against which branch?' });
  return picked ? picked.label : null;
}

async function fetchRef(root, refspec) {
  await run('git', ['fetch', '--quiet', 'origin', refspec], root);
}

function escapeHtml(text) {
  return String(text).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

async function remoteBranches(root) {
  const out = await run('git', ['for-each-ref', '--sort=-committerdate', '--format=%(refname:short)', 'refs/remotes/origin'], root);
  return out.split('\n').map(s => s.trim()).filter(b => b && b !== 'origin' && b !== 'origin/HEAD');
}

/** Run prflow. `mode` is ['--emit-queries'], ['--links', file], or empty for the configured default. */
async function runPrflow(root, base, head, mode = [], format = 'html', ticket = {}, exact = false) {
  const cfg = vscode.workspace.getConfiguration('prflow');
  const args = ['-C', root, '--base', base, '--hops', String(cfg.get('hops', 1))];
  if (head) args.push('--head', head);
  // Compare with that very commit, not with where the branch split from it.
  if (exact) args.push('--exact-base');
  if (mode.length) {
    args.push(...mode);
  } else {
    const scip = cfg.get('scipIndex', '').trim();
    if (scip === 'auto') args.push('--scip', 'auto');
    else if (scip && fs.existsSync(path.resolve(root, scip))) args.push('--scip', path.resolve(root, scip));
  }
  if (!mode.includes('--emit-queries')) args.push('--format', format);
  if (ticket.url) args.push('--ticket-url', ticket.url);
  if (ticket.hint) args.push('--ticket-from', ticket.hint);
  const bin = prflowPath();
  // Each stage's time goes to the log, so a slow run shows where it spent it.
  args.push('--timings');
  const stages = text => { if (log) for (const l of text.trim().split('\n')) log.appendLine(`    ${l}`); };
  try {
    return await run(bin, args, root, stages);
  } catch (e) {
    if (e.code === 'ENOENT') {
      throw new Error(`Could not find the prflow binary (${bin}). This copy of the extension has none bundled for ${process.platform}-${process.arch}. Install prflow with "cargo install --path ." or set "prflow.path" in settings.`);
    }
    if (e.code === 'EACCES' || /operation not permitted|cannot be opened|killed/i.test(e.message || '')) {
      throw new Error(`macOS blocked the bundled prflow binary. Run this once in a terminal, then try again: xattr -dr com.apple.quarantine "${path.dirname(bin)}"`);
    }
    throw e;
  }
}

/**
 * Ask the editor's language server the questions prflow needs answered, and write the
 * answers to a file for `prflow --links`. Returns null when it could not answer.
 * Only valid when the analysed code is the code on disk.
 */
async function editorLinks(root, base, patient = false, exact = false, ticket = {}, onReport = null) {
  // With onReport, the same run also writes the report matched by name, to show while the editor answers.
  const reportFile = onReport ? path.join(os.tmpdir(), `prflow-first-${process.pid}-${Date.now()}.html`) : '';
  const mode = reportFile ? ['--emit-queries', '--format', 'html', '-o', reportFile] : ['--emit-queries'];
  const queries = JSON.parse(await timed('prflow: list lookups', () => runPrflow(root, base, null, mode, 'html', ticket, exact)));
  if (reportFile) {
    const html = fs.readFileSync(reportFile, 'utf8');
    fs.unlink(reportFile, () => {});
    onReport(html, queries.refs.length > 0 || queries.defs.length > 0);
  }
  if (!queries.refs.length && !queries.defs.length) return null;
  const budgetMs = 1000 * vscode.workspace.getConfiguration('prflow').get('lookupBudgetSeconds', 20);
  const deadline = Date.now() + budgetMs;
  const opened = new Map();
  const open = file => {
    if (!opened.has(file)) {
      const uri = vscode.Uri.file(path.join(root, file));
      opened.set(file, vscode.workspace.openTextDocument(uri).then(() => uri, () => null));
    }
    return opened.get(file);
  };
  const rel = uri => {
    const p = uri.fsPath;
    return p.startsWith(root + path.sep) ? path.relative(root, p).split(path.sep).join('/') : null;
  };

  const definitions = [];
  // Definitions reached from a member call: candidates for "who implements this".
  const implCalls = new Set((queries.impls || []).map(q => `${q.file}:${q.line}:${q.col}`));
  const implTargets = new Map();
  let asked = 0;
  // A few at a time: the language server answers in order anyway, and this keeps it responsive.
  const lookupDefinition = async q => {
    const uri = await open(q.file);
    if (!uri || Date.now() > deadline) return;
    asked++;
    const found = await vscode.commands.executeCommand('vscode.executeDefinitionProvider', uri, new vscode.Position(q.line, q.col));
    for (const loc of found || []) {
      const target = loc.targetUri || loc.uri;
      const range = loc.targetSelectionRange || loc.targetRange || loc.range;
      const file = target && rel(target);
      if (file && range) {
        definitions.push({ file: q.file, line: q.line, col: q.col, to_file: file, to_line: range.start.line, to_col: range.start.character });
        if (implCalls.has(`${q.file}:${q.line}:${q.col}`)) {
          implTargets.set(`${file}:${range.start.line}:${range.start.character}`, { file, line: range.start.line, col: range.start.character });
        }
        return;
      }
    }
  };
  await timed(`editor: ${queries.refs.length} definition lookups`, async () => {
    for (let i = 0; i < queries.refs.length; i += 8) {
      await Promise.all(queries.refs.slice(i, i + 8).map(q => lookupDefinition(q).catch(() => {})));
    }
  });
  // Right after a branch switch the language server is still reloading and answers nothing; give it a moment.
  for (let attempt = 0; patient && queries.refs.length && definitions.length === 0 && attempt < 5 && Date.now() < deadline; attempt++) {
    await new Promise(resolve => setTimeout(resolve, 3000));
    await timed('editor: retrying definition lookups', async () => {
      for (let i = 0; i < queries.refs.length; i += 8) {
        await Promise.all(queries.refs.slice(i, i + 8).map(q => lookupDefinition(q).catch(() => {})));
      }
    });
  }
  if (queries.refs.length >= 10 && definitions.length === 0) {
    if (log) log.appendLine('editor: the language server returned no definitions (still loading, or not a supported language); using name matching');
    return null;
  }

  const references = [];
  await timed(`editor: ${queries.defs.length} reference lookups`, async () => {
    for (const q of queries.defs) {
      if (Date.now() > deadline) break;
      const uri = await open(q.file);
      if (!uri) continue;
      asked++;
      let found = [];
      try {
        found = (await vscode.commands.executeCommand('vscode.executeReferenceProvider', uri, new vscode.Position(q.line, q.col))) || [];
      } catch { /* treat as no references */ }
      const uses = [];
      for (const loc of found) {
        const file = loc.uri && rel(loc.uri);
        if (file) uses.push({ file, line: loc.range.start.line, col: loc.range.start.character });
      }
      references.push({ file: q.file, line: q.line, col: q.col, uses });
    }
  });
  const implementations = [];
  const targets = [...implTargets.values()];
  const lookupImplementations = async t => {
    if (Date.now() > deadline) return;
    const uri = await open(t.file);
    if (!uri) return;
    asked++;
    const found = (await vscode.commands.executeCommand('vscode.executeImplementationProvider', uri, new vscode.Position(t.line, t.col))) || [];
    const seen = new Set();
    const impls = [];
    for (const loc of found) {
      const target = loc.targetUri || loc.uri;
      const range = loc.targetSelectionRange || loc.targetRange || loc.range;
      const file = target && rel(target);
      if (!file || !range) continue;
      const at = { file, line: range.start.line, col: range.start.character };
      const key = `${file}:${at.line}:${at.col}`;
      if (key === `${t.file}:${t.line}:${t.col}` || seen.has(key)) continue;
      seen.add(key);
      impls.push(at);
    }
    if (impls.length) implementations.push({ file: t.file, line: t.line, col: t.col, impls });
  };
  await timed(`editor: ${targets.length} implementation lookups`, async () => {
    for (let i = 0; i < targets.length; i += 8) {
      await Promise.all(targets.slice(i, i + 8).map(t => lookupImplementations(t).catch(() => {})));
    }
  });
  const total = queries.refs.length + queries.defs.length + targets.length;
  if (log && asked < total) log.appendLine(`editor: stopped after ${budgetMs / 1000} s with ${asked} of ${total} lookups done; the rest are left unlinked`);
  const file = path.join(os.tmpdir(), `prflow-links-${process.pid}-${Date.now()}.json`);
  fs.writeFileSync(file, JSON.stringify({ definitions, references, implementations }));
  return file;
}

/** Bar at the top of the report: what is being compared, and a dropdown to switch target. */
function targetBar(base, defaultBase, defaultNote, branches, extra = '') {
  const names = [defaultBase, ...branches.filter(b => b !== defaultBase)].filter(Boolean);
  if (!names.includes(base)) names.unshift(base);
  const options = names.map(b =>
    `<option value="${escapeHtml(b)}"${b === base ? ' selected' : ''}>${escapeHtml(b)}${b === defaultBase && defaultNote ? ` (${escapeHtml(defaultNote)})` : ''}</option>`).join('');
  const note = base === defaultBase ? '' : ` <span class="note">Not the ${escapeHtml(defaultNote || 'default')}: the report shows everything that differs from this branch.</span>`;
  return `<div class="hostbar"><label for="prflow-base">Compared against</label><select id="prflow-base" data-post="base" aria-label="Target branch">${options}</select>${note}${extra}</div>`;
}

const RETURN_KEY = 'prflow.returnTo';

async function gitSucceeds(root, args) {
  try {
    await run('git', args, root);
    return true;
  } catch {
    return false;
  }
}

async function trackedChanges(root) {
  const out = await run('git', ['status', '--porcelain', '--untracked-files=no'], root);
  return out.split('\n').filter(l => l.trim()).length;
}

function unsavedFiles() {
  return vscode.workspace.textDocuments.filter(d => d.isDirty && d.uri.scheme === 'file').length;
}

/**
 * Check out a pull request's commit so the editor can resolve its references, stashing
 * local changes first. Returns what is needed to undo it, or null if the user declined.
 */
async function reviewCheckout(root, review) {
  if (unsavedFiles()) throw new Error('Save or discard your unsaved files before switching branches.');
  const gitDir = path.resolve(root, (await run('git', ['rev-parse', '--git-dir'], root)).trim());
  if (['MERGE_HEAD', 'CHERRY_PICK_HEAD', 'REVERT_HEAD', 'rebase-merge', 'rebase-apply'].some(f => fs.existsSync(path.join(gitDir, f)))) {
    throw new Error('A merge, rebase or cherry-pick is in progress. Finish or abort it before switching branches.');
  }
  let from = (await run('git', ['rev-parse', '--abbrev-ref', 'HEAD'], root)).trim();
  const detached = from === 'HEAD';
  if (detached) from = (await run('git', ['rev-parse', 'HEAD'], root)).trim();
  const changes = await trackedChanges(root);
  // git diff --quiet exits 1 when the files differ.
  const lockChanged = !(await gitSucceeds(root, ['diff', '--quiet', 'HEAD', review.ref, '--', 'pnpm-lock.yaml', 'package-lock.json', 'yarn.lock']));

  const label = detached ? from.slice(0, 10) : from;
  // A branch of this repository is checked out by name, so you can run, commit and push on it.
  // A fork's has no branch here, so its commit is checked out without one.
  const branch = review.branch || '';
  let how = `The pull request's commit is checked out without moving any of your branches.`;
  let ff = false;
  if (branch) {
    const local = await gitSucceeds(root, ['rev-parse', '--verify', '--quiet', `refs/heads/${branch}`]);
    if (!local) how = `A local branch ${branch} is created from the pull request and checked out.`;
    else if (await gitSucceeds(root, ['diff', '--quiet', `refs/heads/${branch}`, review.ref])) how = `Your branch ${branch} is checked out; it matches the pull request.`;
    else if (await gitSucceeds(root, ['merge-base', '--is-ancestor', `refs/heads/${branch}`, review.ref])) {
      ff = true;
      how = `Your branch ${branch} is checked out and fast-forwarded to the pull request's latest commit.`;
    } else how = `Your branch ${branch} is checked out as it is: it has commits the pull request does not, so the report shows your copy.`;
  }
  const detail = [
    changes ? `Your ${changes} changed file${changes === 1 ? '' : 's'} will be stashed as "prflow: before reviewing #${review.number}" and restored when you return.` : 'You have no uncommitted changes, so nothing is stashed.',
    `${how} Use "Return to ${label}" in the report to go back.`,
    lockChanged ? 'This pull request changes the lockfile. Links may be off until you install dependencies.' : '',
  ].filter(Boolean).join('\n\n');
  const answer = await vscode.window.showWarningMessage(`Switch to ${branch || `pull request #${review.number}`} for exact links?`, { modal: true, detail }, 'Switch');
  if (answer !== 'Switch') return null;

  let stash = '';
  if (changes) {
    await run('git', ['stash', 'push', '-m', `prflow: before reviewing #${review.number} (was on ${label})`], root);
    stash = (await run('git', ['rev-parse', 'stash@{0}'], root)).trim();
  }
  const undo = { from, label, stash, number: review.number, to: branch };
  // Record it before switching, so it survives a crash or a closed window.
  await workspaceState.update(RETURN_KEY, undo);
  try {
    if (!branch) await run('git', ['checkout', '--quiet', '--detach', review.ref], root);
    else if (!(await gitSucceeds(root, ['rev-parse', '--verify', '--quiet', `refs/heads/${branch}`]))) {
      await run('git', ['switch', '--quiet', '--create', branch, '--track', `origin/${branch}`], root);
    } else {
      await run('git', ['switch', '--quiet', branch], root);
      if (ff) await run('git', ['merge', '--quiet', '--ff-only', review.ref], root);
    }
  } catch (e) {
    if (stash) await gitSucceeds(root, ['stash', 'pop', '--quiet']);
    await workspaceState.update(RETURN_KEY, undefined);
    throw new Error(`Could not check out #${review.number}; nothing was changed. ${e.message}`);
  }
  if (log) log.appendLine(`checked out ${branch || `#${review.number}`} for review; was on ${label}${stash ? `, changes stashed as ${stash.slice(0, 10)}` : ''}`);
  return undo;
}

/** Undo `reviewCheckout`: go back to the original branch and restore the stash. */
async function reviewReturn(root, undo) {
  if (unsavedFiles()) throw new Error('Save or discard your unsaved files before switching back.');
  if (await trackedChanges(root)) {
    throw new Error('You changed files while on the review checkout. Commit, stash or discard them, then return.');
  }
  await run('git', ['checkout', '--quiet', undo.from], root);
  await workspaceState.update(RETURN_KEY, undefined);
  if (undo.stash) {
    const list = (await run('git', ['stash', 'list', '--format=%H'], root)).split('\n').map(l => l.trim());
    const index = list.indexOf(undo.stash);
    if (index < 0) throw new Error(`Back on ${undo.label}, but the stash made earlier is no longer in "git stash list".`);
    try {
      await run('git', ['stash', 'pop', '--quiet', `stash@{${index}}`], root);
    } catch (e) {
      throw new Error(`Back on ${undo.label}, but your stashed changes did not apply cleanly. They are still in "git stash list" as "prflow: before reviewing #${undo.number}". ${e.message}`);
    }
  }
  if (log) log.appendLine(`returned to ${undo.label}${undo.stash ? ' and restored the stash' : ''}`);
}

async function githubToken(interactive) {
  const session = await vscode.authentication.getSession('github', ['repo'], interactive ? { createIfNone: true } : { silent: true });
  return session ? session.accessToken : '';
}

/** Call GitHub's REST API. Returns { ok, data, error } and never throws for an HTTP error. */
async function githubRest(method, route, body) {
  const res = await fetch(`https://api.github.com${route}`, {
    method,
    headers: { Authorization: `Bearer ${await githubToken(true)}`, Accept: 'application/vnd.github+json', 'Content-Type': 'application/json', 'User-Agent': 'prflow-vscode' },
    body: body ? JSON.stringify(body) : undefined,
  });
  const data = await res.json().catch(() => ({}));
  const error = res.ok ? '' : (data.errors && data.errors[0] && (data.errors[0].message || data.errors[0])) || data.message || `${res.status} ${res.statusText}`;
  return { ok: res.ok, data, error: typeof error === 'string' ? error : JSON.stringify(error) };
}

/** Call GitHub's GraphQL API. Null when not signed in and not `interactive`; throws on an error. */
async function githubGraphql(query, variables, interactive = false) {
  const token = await githubToken(interactive);
  if (!token) return null;
  const res = await fetch('https://api.github.com/graphql', {
    method: 'POST',
    headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json', 'User-Agent': 'prflow-vscode' },
    body: JSON.stringify({ query, variables }),
  });
  if (!res.ok) throw new Error(`GitHub returned ${res.status} ${res.statusText}`);
  const body = await res.json();
  if (body.errors && body.errors.length) throw new Error(body.errors[0].message);
  return body.data;
}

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
/** Failing checks, the problems they point at in the code, and the issues the pull request closes. */
async function prChecks(pr) {
  const data = await githubGraphql(CI_QUERY, { owner: pr.owner, repo: pr.repo, number: pr.number });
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
async function viewedFiles(pr) {
  const out = [];
  let after = null;
  for (let page = 0; page < 10; page++) {
    const data = await githubGraphql(FILES_QUERY, { owner: pr.owner, repo: pr.repo, number: pr.number, after });
    const files = data && data.repository && data.repository.pullRequest && data.repository.pullRequest.files;
    if (!files) return null;
    out.push(...files.nodes.filter(f => f && f.viewerViewedState === 'VIEWED').map(f => f.path));
    if (!files.pageInfo.hasNextPage) return out;
    after = files.pageInfo.endCursor;
  }
  return null;
}

const HEAD_QUERY = `query($owner: String!, $repo: String!, $number: Int!) {
  repository(owner: $owner, name: $repo) { pullRequest(number: $number) { headRefOid } }
}`;

/** The commit the pull request points at on GitHub right now, or '' when it cannot be read. */
async function prHead(pr) {
  const data = await githubGraphql(HEAD_QUERY, { owner: pr.owner, repo: pr.repo, number: pr.number });
  const p = data && data.repository && data.repository.pullRequest;
  return p ? p.headRefOid : '';
}

/**
 * Live state of a pull request: its head commit, checks, review decision, description,
 * conversations, your last review, and which files you have marked viewed.
 */
async function prDetails(pr) {
  const vars = { owner: pr.owner, repo: pr.repo, number: pr.number };
  const [data, ci] = await Promise.all([githubGraphql(DETAILS_QUERY, vars), prChecks(pr).catch(e => {
    if (log) log.appendLine(`checks: ${e.message || e}`);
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
    const more = await githubGraphql(FILES_QUERY, { ...vars, after: page.endCursor });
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

/** Resolve or reopen a conversation. */
async function resolveThread(threadId, resolved) {
  const name = resolved ? 'resolveReviewThread' : 'unresolveReviewThread';
  try {
    await githubGraphql(`mutation($id: ID!) { ${name}(input: { threadId: $id }) { thread { isResolved } } }`, { id: String(threadId) }, true);
    return { ok: true };
  } catch (e) {
    return { ok: false, error: `Not changed: GitHub did not accept it (${e.message || e}).` };
  }
}

/** Tick or untick GitHub's "Viewed" box for one file of the pull request. */
async function setViewed(prId, file, viewed) {
  const name = viewed ? 'markFileAsViewed' : 'unmarkFileAsViewed';
  try {
    await githubGraphql(`mutation($id: ID!, $path: String!) { ${name}(input: { pullRequestId: $id, path: $path }) { clientMutationId } }`, { id: prId, path: file }, true);
    return { ok: true };
  } catch (e) {
    return { ok: false, error: `Viewed was not updated on GitHub (${e.message || e}).` };
  }
}

/** Comment on the pull request as a whole. */
async function issueComment(pr, body) {
  if (!body || !body.trim()) return { ok: false, error: 'Write something first.' };
  const res = await githubRest('POST', `/repos/${pr.owner}/${pr.repo}/issues/${pr.number}/comments`, { body: body.trim() });
  return res.ok ? { ok: true, url: res.data.html_url } : { ok: false, error: `Not posted: GitHub did not accept it (${res.error}).` };
}

// ---- Tests to run.
const shellQuote = text => (/^[\w@%+=:,./-]+$/.test(text) ? text : `'${text.replace(/'/g, `'\\''`)}'`);

/** How a package runs its tests, from its package.json (looking upwards as far as the repository root). */
function jsRunner(dir, root) {
  for (let d = dir; d.startsWith(root); d = path.dirname(d)) {
    let pkg = null;
    try {
      pkg = JSON.parse(fs.readFileSync(path.join(d, 'package.json'), 'utf8'));
    } catch { /* no package.json here, or not readable */ }
    if (pkg) {
      const deps = { ...pkg.dependencies, ...pkg.devDependencies };
      const script = (pkg.scripts && pkg.scripts.test) || '';
      if (deps.vitest || /\bvitest\b/.test(script)) return 'vitest run';
      if (deps.jest || deps['ts-jest'] || pkg.jest || /\bjest\b/.test(script) || fs.readdirSync(d).some(f => /^jest\.config\./.test(f))) return 'jest';
      if (deps.mocha || /\bmocha\b/.test(script)) return 'mocha';
    }
    if (d === root) break;
  }
  return '';
}

/**
 * A shell command that runs just these test files, worked out from the files' own projects.
 * Returns { command, skipped } where `skipped` lists files no runner was found for.
 */
function testCommand(root, files) {
  const custom = vscode.workspace.getConfiguration('prflow').get('testCommand', '').trim();
  const list = [...new Set(files)].filter(f => typeof f === 'string' && path.resolve(root, f).startsWith(root + path.sep));
  if (custom) {
    const args = list.map(shellQuote).join(' ');
    return { command: custom.includes('{files}') ? custom.replace('{files}', args) : `${custom} ${args}`, skipped: [] };
  }
  const exec = fs.existsSync(path.join(root, 'pnpm-lock.yaml')) ? 'pnpm exec' : fs.existsSync(path.join(root, 'yarn.lock')) ? 'yarn' : 'npx';
  const nearest = (file, marker) => {
    for (let d = path.dirname(path.resolve(root, file)); d.startsWith(root); d = path.dirname(d)) {
      if (fs.existsSync(path.join(d, marker))) return d;
      if (d === root) break;
    }
    return root;
  };
  // One command per project folder: dir -> { tool, args }.
  const groups = new Map();
  const add = (dir, tool, arg) => {
    const key = `${dir}\n${tool}`;
    if (!groups.has(key)) groups.set(key, { dir, tool, args: [] });
    if (arg && !groups.get(key).args.includes(arg)) groups.get(key).args.push(arg);
  };
  const skipped = [];
  for (const file of list) {
    const full = path.resolve(root, file), ext = path.extname(file).toLowerCase();
    if (/^\.(c|m)?(j|t)sx?$/.test(ext)) {
      const dir = nearest(file, 'package.json'), runner = jsRunner(dir, root);
      if (runner) add(dir, `${exec} ${runner}`, path.relative(dir, full).split(path.sep).join('/'));
      else skipped.push(file);
    } else if (ext === '.py') {
      add(root, 'python -m pytest', file);
    } else if (ext === '.go') {
      add(root, 'go test', './' + path.dirname(file).split(path.sep).join('/'));
    } else if (ext === '.rs') {
      const dir = nearest(file, 'Cargo.toml');
      // A file directly under tests/ is its own test target; tests inside src run with the crate's.
      const inTests = path.dirname(full) === path.join(dir, 'tests');
      add(dir, inTests ? `cargo test --test ${shellQuote(path.basename(file, '.rs'))}` : 'cargo test', '');
    } else {
      skipped.push(file);
    }
  }
  // A crate's plain "cargo test" already runs its tests/ targets.
  for (const [key, g] of groups) {
    if (g.tool.startsWith('cargo test --test') && groups.has(`${g.dir}\ncargo test`)) groups.delete(key);
  }
  const parts = [...groups.values()].map(g => {
    const cmd = [g.tool, ...g.args.map(shellQuote)].join(' ');
    return g.dir === root ? cmd : `(cd ${shellQuote(path.relative(root, g.dir).split(path.sep).join('/'))} && ${cmd})`;
  });
  return { command: parts.join(' && '), skipped };
}

let testTerminal = null;
/** Run the test files in a terminal at the repository root. `notCheckedOut` names the pull request when its code is not on disk. */
async function runTests(root, files, notCheckedOut) {
  const { command, skipped } = testCommand(root, files);
  if (!command) {
    vscode.window.showWarningMessage('PR Flow: could not work out how to run these tests. Set "prflow.testCommand" in settings, with {files} where the files go.');
    return;
  }
  if (notCheckedOut) {
    const go = await vscode.window.showWarningMessage(
      `Your files are not on ${notCheckedOut}, so these tests would run against the code you have checked out, not the pull request's.`, { modal: true }, 'Run anyway');
    if (go !== 'Run anyway') return;
  }
  if (!testTerminal || testTerminal.exitStatus !== undefined) testTerminal = vscode.window.createTerminal({ name: 'PR Flow tests', cwd: root });
  testTerminal.show(true);
  testTerminal.sendText(command);
  if (skipped.length) vscode.window.showInformationMessage(`PR Flow: no test runner found for ${skipped.length === 1 ? skipped[0] : `${skipped.length} of the files`}, so ${skipped.length === 1 ? 'it was' : 'they were'} left out.`);
}

/** GitHub's "Files changed" page at one line: a file is anchored by the SHA-256 of its path. */
function lineOnGitHub(pr, file, line) {
  return `${pr.url}/files#diff-${crypto.createHash('sha256').update(file).digest('hex')}R${line}`;
}

/**
 * Why a line number here might not be the same line on GitHub, or '' when it is.
 * Line numbers only mean the same thing if the code analysed is the code GitHub has.
 */
async function copyDiffers(root, pr, commit, head) {
  if (commit) return '';
  let localSha = '';
  try {
    localSha = (await run('git', ['rev-parse', head || 'HEAD'], root)).trim();
  } catch { /* treated as a mismatch */ }
  const dirty = !head && (await trackedChanges(root)) > 0;
  return localSha !== pr.headOid || dirty
    ? 'your copy of this branch differs from the pull request on GitHub, so line numbers may point somewhere else there. Pull or push so they match, or comment on GitHub.'
    : '';
}

const lineComment = c => ({
  path: c.file, line: c.line, side: 'RIGHT', body: String(c.body || '').trim(),
  // A comment on several lines names the first one too.
  ...(c.startLine && c.startLine < c.line ? { start_line: c.startLine, start_side: 'RIGHT' } : {}),
});

/**
 * Post a comment on one line (or a run of lines) of the pull request, as a single review comment
 * that is visible straight away. Returns { ok, url } or { ok: false, error, url }.
 */
async function commentOnLine(root, pr, commit, head, file, line, body, startLine) {
  const url = lineOnGitHub(pr, file, line);
  if (!body || !body.trim()) return { ok: false, error: 'Write something first.', url };
  const differs = await copyDiffers(root, pr, commit, head);
  if (differs) return { ok: false, url, error: `Not posted: ${differs}` };
  const res = await githubRest('POST', `/repos/${pr.owner}/${pr.repo}/pulls/${pr.number}/comments`,
    { commit_id: commit || pr.headOid, ...lineComment({ file, line, startLine, body }) });
  return res.ok ? { ok: true, url: res.data.html_url || url } : { ok: false, url, error: `Not posted: GitHub did not accept it (${res.error}).` };
}

/** Submit a review: the waiting line comments, an optional overall comment, and a verdict. */
async function submitReview(root, pr, commit, head, event, body, comments) {
  const list = (Array.isArray(comments) ? comments : []).filter(c => c && c.file && c.line && String(c.body || '').trim());
  if (!['COMMENT', 'APPROVE', 'REQUEST_CHANGES'].includes(event)) return { ok: false, error: 'Unknown kind of review.' };
  if (event === 'REQUEST_CHANGES' && !body) return { ok: false, error: 'Say what needs changing in the overall comment first.' };
  if (event === 'COMMENT' && !body && !list.length) return { ok: false, error: 'There is nothing to submit yet.' };
  if (list.length) {
    const differs = await copyDiffers(root, pr, commit, head);
    if (differs) return { ok: false, url: pr.url, error: `Not submitted: ${differs}` };
  }
  const res = await githubRest('POST', `/repos/${pr.owner}/${pr.repo}/pulls/${pr.number}/reviews`,
    { commit_id: commit || pr.headOid, event, body: body || '', comments: list.map(lineComment) });
  return res.ok ? { ok: true, url: res.data.html_url || pr.url } : { ok: false, url: pr.url, error: `Not submitted: GitHub did not accept it (${res.error}).` };
}

async function replyToThread(pr, commentId, body) {
  if (!body || !body.trim()) return { ok: false, error: 'Write something first.' };
  const res = await githubRest('POST', `/repos/${pr.owner}/${pr.repo}/pulls/${pr.number}/comments/${Number(commentId)}/replies`, { body: body.trim() });
  return res.ok ? { ok: true, url: res.data.html_url } : { ok: false, error: `Not posted: GitHub did not accept it (${res.error}).` };
}

/** First issue key in some text: capital letters, a dash, digits (ABC-123). Same rule as prflow uses. */
function ticketKey(text) {
  const m = /(?<![A-Za-z0-9])([A-Z][A-Z0-9]+-\d+)/.exec(text || '');
  return m ? m[1] : '';
}

/**
 * Work out where a ticket key links to, without being told: the setting if there is one,
 * the repository's GitHub autolinks, a tracker link in the pull request description or recent
 * commit messages, or what was found last time. Returns a URL or template for --ticket-url.
 */
async function ticketLink(root, repo, key, texts) {
  const configured = vscode.workspace.getConfiguration('prflow').get('ticketUrl', '').trim();
  if (configured || !key) return configured;
  const prefix = key.slice(0, key.lastIndexOf('-') + 1), num = key.slice(prefix.length);
  if (repo) {
    try {
      const session = await vscode.authentication.getSession('github', ['repo'], { silent: true });
      const res = session && await fetch(`https://api.github.com/repos/${repo.owner}/${repo.repo}/autolinks`, {
        headers: { Authorization: `Bearer ${session.accessToken}`, Accept: 'application/vnd.github+json', 'User-Agent': 'prflow-vscode' },
      });
      const links = res && res.ok ? await res.json() : [];
      const hit = Array.isArray(links) && links.find(l => l.key_prefix === prefix);
      if (hit) return hit.url_template.replace('<num>', num);
    } catch { /* not allowed to read autolinks, or offline */ }
  }
  let log = '';
  try {
    log = await run('git', ['log', '--max-count=300', '--format=%B'], root);
  } catch { /* no history to read */ }
  // A link that ends in an issue key, e.g. https://team.atlassian.net/browse/ABC-12.
  const found = /https?:\/\/[^\s)\]>"'`]*?\/(?:browse|issues?)\/(?=[A-Z][A-Z0-9]+-\d+)/.exec([...texts, log].join('\n'));
  if (found) {
    const template = `${found[0]}{key}`;
    await workspaceState.update('prflow.ticketTemplate', template);
    return template;
  }
  return workspaceState.get('prflow.ticketTemplate', '');
}

/** Open VS Code's own side-by-side diff of one file: as it was at the merge base, against the analysed version. */
async function openDiff(root, base, head, file, line, exact = false) {
  const full = path.resolve(root, file);
  if (!full.startsWith(root + path.sep)) return;
  const uri = vscode.Uri.file(full);
  const mergeBase = exact ? base : (await run('git', ['merge-base', base, head || 'HEAD'], root)).trim();
  const git = vscode.extensions.getExtension('vscode.git');
  const api = git && (git.isActive ? git.exports : await git.activate()).getAPI(1);
  const existed = await gitSucceeds(root, ['cat-file', '-e', `${mergeBase}:${file}`]);
  const at = new vscode.Range(Math.max(0, line - 1), 0, Math.max(0, line - 1), 0);
  if (!api || !existed) {
    // No earlier version to compare with (a new file), or the Git extension is off: show the file.
    if (fs.existsSync(full)) await vscode.window.showTextDocument(uri, { viewColumn: vscode.ViewColumn.Beside, selection: at });
    return;
  }
  // A deleted file has nothing to compare with: show it as it was.
  const still = head ? await gitSucceeds(root, ['cat-file', '-e', `${head}:${file}`]) : fs.existsSync(full);
  if (!still) {
    await vscode.window.showTextDocument(api.toGitUri(uri, mergeBase), { viewColumn: vscode.ViewColumn.Beside, selection: at });
    return;
  }
  const right = head ? api.toGitUri(uri, head) : uri;
  await vscode.commands.executeCommand('vscode.diff', api.toGitUri(uri, mergeBase), right,
    `${path.basename(file)} (${/^[0-9a-f]{40}$/.test(base) ? base.slice(0, 8) : base} to ${head || 'working tree'})`, { viewColumn: vscode.ViewColumn.Beside, selection: at });
}

/**
 * Show a report in a panel.
 *
 * `view` is { root, title, base, head, defaultNote, note, review }. `head` is a git ref, or
 * null to analyse the files on disk (which is when the editor can resolve references).
 * `review`, for a pull request that is not checked out, is { number, ref } and enables the
 * "check out for exact links" button. The bar at the top also switches the target branch.
 */
async function showReport(view) {
  const { root, title, defaultNote } = view;
  const defaultBase = view.base;
  let base = view.base, head = view.head, note = view.note || '', undo = null, patient = false;
  // Switched to this pull request earlier (from the sidebar, or before a reload): offer the way back here.
  const saved = workspaceState.get(RETURN_KEY);
  if (saved && view.pr && saved.number === view.pr.number) undo = saved;
  const reviewKey = `prflow.reviewed.${view.key || title}`;
  const pendingKey = `prflow.pending.${view.key || title}`;
  // Latest state of the pull request on GitHub, and whether only the changes since your review are shown.
  let details = null, since = false, sinceExact = false;
  // Ticks for one commit, or for the changes since a review, are kept apart from those for the whole change.
  const ticksKey = () => (commit ? `${reviewKey}@${commit}` : since && details && details.lastReview ? `${reviewKey}@since-${details.lastReview.oid}` : reviewKey);
  // Only the whole pull request against its own target matches what GitHub's Viewed boxes are about.
  const wholePr = () => !commit && !since && base === defaultBase;
  /** The commit you last reviewed, fetched if need be. `exact` when the branch was rewritten since. */
  const reviewedCommit = async () => {
    const oid = details.lastReview.oid;
    const present = () => gitSucceeds(root, ['cat-file', '-e', `${oid}^{commit}`]);
    if (!(await present())) await run('git', ['fetch', '--quiet', 'origin', oid], root).catch(() => {});
    if (!(await present())) throw new Error('The commit you reviewed can no longer be fetched from GitHub, most likely because the branch was force-pushed, so the changes since then cannot be shown.');
    return { oid, exact: !(await gitSucceeds(root, ['merge-base', '--is-ancestor', oid, head || 'HEAD'])) };
  };
  // Where the ticket key in the branch name or title links to.
  const ticket = { hint: view.ticketHint || '', url: '' };
  try {
    const key = ticketKey(view.branch) || ticketKey(view.ticketHint);
    ticket.url = await ticketLink(root, view.pr, key, [view.prBody || '']);
  } catch { /* the key is still shown, without a link */ }
  // Commits of the change, oldest first, for stepping through it one at a time.
  let commit = '';
  let commits = [];
  try {
    const first = (await run('git', ['merge-base', view.base, view.head || 'HEAD'], root)).trim();
    commits = (await run('git', ['log', '--reverse', '--max-count=200', '--format=%H%x09%s', `${first}..${view.head || 'HEAD'}`], root))
      .split('\n').filter(Boolean).map(l => { const [sha, ...rest] = l.split('\t'); return { sha, subject: rest.join(' ') }; });
  } catch { /* no commit picker */ }
  let branches = [];
  try {
    branches = await remoteBranches(root);
  } catch { /* the dropdown just has the one entry */ }
  const media = vscode.Uri.joinPath(extensionUri, 'media');
  const panel = vscode.window.createWebviewPanel('prflow', title, vscode.ViewColumn.Active, {
    enableScripts: true,
    retainContextWhenHidden: true,
    localResourceRoots: [media],
  });
  // Mermaid ships with the extension, so diagrams need no network.
  const mermaid = panel.webview.asWebviewUri(vscode.Uri.joinPath(media, 'mermaid.min.js'));

  // onFirst gets the report matched by name as soon as it exists, while the editor still answers lookups.
  const analyse = async (format = 'html', onFirst = null) => {
    if (commit) {
      // One commit against its parent. That code is not what is on disk, so links are matched by name.
      return timed(`prflow for commit ${commit.slice(0, 8)}`, () => runPrflow(root, `${commit}^`, commit, [], format, ticket));
    }
    let from = base, exact = false;
    if (since) {
      const reviewedAt = await reviewedCommit();
      from = reviewedAt.oid;
      exact = sinceExact = reviewedAt.exact;
    }
    // The editor can only answer for the code on disk, which is what is analysed when `head` is null.
    const useEditor = !head && vscode.workspace.getConfiguration('prflow').get('exactReferences', true);
    let links = null, named = null;
    if (useEditor) {
      try {
        links = await editorLinks(root, from, patient, exact, ticket, onFirst && ((html, pending) => {
          named = html;
          if (pending) onFirst(html);
        }));
      } catch (e) {
        if (log) log.appendLine(`editor: lookups failed (${e.message || e}); using name matching`);
      }
    }
    // Without editor answers the second run would only repeat the first.
    if (!links && named) return named;
    try {
      return await timed(`prflow against ${from.slice(0, 40)}${links ? ' with editor links' : ''}`, () => runPrflow(root, from, head, links ? ['--links', links] : [], format, ticket, exact));
    } finally {
      if (links) fs.unlink(links, () => {});
    }
  };
  // Only the latest render may paint: a slower, older one must not replace a newer report.
  let renders = 0;
  // Where the reader is in the page, reported by it, so the report with exact links can open at the same place.
  let viewState = null;
  // A report with exact links held back because the reader was typing or had a diagram open full-window.
  let waiting = null;
  const render = async () => {
    const seq = ++renders;
    waiting = null;
    viewState = null;
    // The pull request's state on GitHub is fetched while prflow runs.
    const state = view.pr
      ? timed('pull request state', () => prDetails(view.pr)).catch(e => {
        // Show the report without checks, conversations and the rest.
        if (log) log.appendLine(`pull request state: ${e.message || e}`);
        return null;
      })
      : Promise.resolve(null);
    // Changes since your review need your last review before anything is analysed.
    if (since) {
      details = await state;
      if (!(details && details.lastReview)) since = false;
    }
    // The first look does not wait for GitHub: without its state yet, it shows no checks or conversations.
    let arrived = false, early = null;
    state.then(v => { arrived = true; early = v; });
    let shown = false;
    const html = await analyse('html', async first => {
      if (seq !== renders) return;
      details = arrived ? early : null;
      await paint(first, 'first');
      shown = true;
    });
    const got = await state;
    if (seq !== renders) return;
    details = got;
    if (log && view.pr) log.appendLine(`viewed sync: ${!details ? 'off, no pull request state' : !details.filesComplete ? 'off, too many files' : !wholePr() ? 'off, not the whole pull request against its target' : `on, ${details.viewed.length} of ${details.filesTotal} files viewed`}`);
    await paint(html, shown ? 'upgrade' : 'full');
    if (view.pr) await markSeen(view.pr);
  };
  /**
   * Put a report in the panel. 'first' is matched by name while exact links are on their way; 'upgrade' replaces it
   * at the reader's place, or waits behind a button while they are typing or have a diagram open full-window.
   */
  const paint = async (html, how) => {
    if (how === 'upgrade' && viewState && viewState.busy) {
      waiting = html;
      panel.webview.postMessage({ type: 'linksReady' });
      return;
    }
    const last = details && details.lastReview;
    const day = iso => { const d = new Date(iso); return isNaN(d) ? '' : ` on ${d.toLocaleDateString(undefined, { day: 'numeric', month: 'short' })}`; };
    let extra = note ? ` <span class="note">${escapeHtml(note)}</span>` : '';
    if (since) {
      extra = ` <span class="note">Showing only what changed since your review${day(last.at)}.${sinceExact ? ' The branch was rewritten since then, so this compares directly with the commit you reviewed and can include changes that came in from the target branch.' : ''}</span> <button data-post="since" data-lock>Show the whole pull request</button>${extra}`;
    } else if (last && last.oid !== view.pr.headOid) {
      let count = '';
      try {
        const n = Number((await run('git', ['rev-list', '--count', `${last.oid}..${head || 'HEAD'}`], root)).trim());
        if (n) count = ` (${n} commit${n === 1 ? '' : 's'})`;
      } catch { /* the reviewed commit is not here yet; it is fetched when asked for */ }
      extra += ` <button data-post="since" data-lock title="You reviewed this pull request${day(last.at)}. This shows only what has changed since that review.">Show only changes since my review${count}</button>`;
    }
    if (commits.length > 1 && !since) {
      const options = commits.map((c, i) => `<option value="${c.sha}"${c.sha === commit ? ' selected' : ''}>${i + 1}. ${escapeHtml(c.subject.slice(0, 70))}</option>`).join('');
      extra += ` <select data-post="commit" aria-label="Commit to show"><option value="">All ${commits.length} commits</option>${options}</select>`;
    }
    extra += ' <button data-post="copy" title="Copies the report as Markdown, for a pull request description or comment">Copy summary as Markdown</button>';
    if (how === 'first') extra += ' <span class="note">Links are matched by name for now; exact links from the editor follow in a moment.</span>';
    const host = JSON.stringify({
      // Ticks made in earlier sessions for this pull request or branch.
      reviewed: workspaceState.get(ticksKey(), {}), prUrl: view.prUrl || '',
      pending: workspaceState.get(pendingKey, []),
      threads: details ? details.threads : [], checks: details ? details.checks : '', ci: details ? details.ci : null, decision: details ? details.decision : '',
      description: details ? details.description : null, discussion: details ? details.discussion : [],
      viewed: details ? details.viewed : [], viewedTotal: details ? details.filesTotal : 0,
      syncViewed: !!(details && details.filesComplete && wholePr()),
      restore: how.startsWith('upgrade') ? viewState : null,
      // The report header offers the switch to this pull request's branch, or the way back.
      switchTo: !undo && head && view.review ? (view.review.branch || `#${view.review.number}`) : '',
      returnTo: undo ? undo.label : '',
    }).replace(/</g, '\\u003c');
    panel.webview.html = html
      .replace('<body>', '<body>\n' + (since ? `<div class="hostbar">${extra}</div>` : targetBar(base, defaultBase, defaultNote, branches, extra)))
      .replace('<script type="module">', `<script>window.__prflowHost = ${host};</script>\n<script src="${mermaid}"></script>\n<script type="module">`);
  };
  const withProgress = (text, fn) => vscode.window.withProgress({ location: vscode.ProgressLocation.Notification, title: `PR Flow: ${text}` }, fn);

  // Keep track of open reports, for "Show in PR Flow" from the editor.
  const entry = { panel, root };
  reports.push(entry);
  vscode.commands.executeCommand('setContext', 'prflow.hasReport', true);
  // Viewed marks made or cleared on GitHub while the report is open come across when you look at it again,
  // and every 90 seconds while it is showing.
  let pulling = false, pulledAt = 0;
  const pullViewed = async () => {
    if (!view.pr || !details || !details.filesComplete || !wholePr() || !panel.visible || pulling || Date.now() - pulledAt < 10 * 1000) return;
    pulling = true;
    try {
      const viewed = await viewedFiles(view.pr);
      pulledAt = Date.now();
      if (viewed) panel.webview.postMessage({ type: 'viewedState', viewed });
    } catch { /* try again next time */ } finally {
      pulling = false;
    }
  };
  const focus = vscode.window.onDidChangeWindowState(state => { if (state.focused) pullViewed(); });
  // Notice new commits on the pull request while the report is open.
  let notified = false;
  const watch = view.pr ? setInterval(async () => {
    pullViewed();
    if (notified || !panel.visible) return;
    try {
      const latest = await prHead(view.pr);
      if (latest && latest !== view.pr.headOid) {
        notified = true;
        panel.webview.postMessage({ type: 'prUpdated', text: 'This pull request has new commits on GitHub.' });
      }
    } catch { /* try again next time */ }
  }, 90 * 1000) : null;
  panel.onDidDispose(() => {
    if (watch) clearInterval(watch);
    focus.dispose();
    reports.splice(reports.indexOf(entry), 1);
    vscode.commands.executeCommand('setContext', 'prflow.hasReport', reports.length > 0);
  });
  panel.onDidChangeViewState(() => {
    if (panel.visible) pullViewed();
    if (panel.active) { reports.splice(reports.indexOf(entry), 1); reports.push(entry); }
  });

  panel.webview.onDidReceiveMessage(async msg => {
    if (!msg) return;
    try {
      if (msg.type === 'viewState' && msg.value && typeof msg.value === 'object') {
        viewState = { y: Number(msg.value.y) || 0, current: typeof msg.value.current === 'string' ? msg.value.current : null, busy: !!msg.value.busy };
      } else if (msg.type === 'upgrade' && waiting) {
        const html = waiting;
        waiting = null;
        await paint(html, 'upgrade-now');
      } else if (msg.type === 'base' && typeof msg.value === 'string') {
        await withProgress(`comparing against ${msg.value}`, async () => {
          if (msg.value.startsWith('origin/')) {
            const name = msg.value.slice('origin/'.length);
            await fetchRef(root, `+refs/heads/${name}:refs/remotes/origin/${name}`).catch(() => {});
          }
          base = msg.value;
          commit = '';
          since = false;
          await render();
        });
      } else if (msg.type === 'checkout' && view.review && !undo) {
        const done = await reviewCheckout(root, view.review);
        if (done) {
          undo = done;
          head = null;
          note = `Switched to ${done.to || 'the pull request\'s commit'} for review.`;
          patient = true;
        }
        await withProgress(done ? `resolving links for #${view.review.number}` : 'refreshing', render);
        patient = false;
      } else if (msg.type === 'return' && undo) {
        const back = undo;
        await withProgress(`returning to ${back.label}`, async () => {
          await reviewReturn(root, back);
          undo = null;
          head = view.head;
          note = view.note || '';
          await render();
        });
      } else if (msg.type === 'commit' && typeof msg.value === 'string' && (!msg.value || commits.some(c => c.sha === msg.value))) {
        commit = msg.value;
        since = false;
        await withProgress(commit ? `showing commit ${commit.slice(0, 8)}` : 'showing all commits', render);
      } else if (msg.type === 'since' && view.pr) {
        since = !since;
        commit = '';
        try {
          await withProgress(since ? 'showing changes since your review' : 'showing the whole pull request', render);
        } catch (e) {
          since = false;
          throw e;
        }
      } else if (['comment', 'reply', 'submitReview', 'resolve', 'viewed', 'issueComment'].includes(msg.type) && view.pr) {
        // Each of these is answered, so the report can show the outcome where it was asked.
        let result;
        try {
          if (msg.type === 'comment') {
            result = await commentOnLine(root, view.pr, commit, head, String(msg.file || ''), Number(msg.line) || 1, String(msg.body || ''), Number(msg.startLine) || 0);
          } else if (msg.type === 'reply') {
            result = await replyToThread(view.pr, msg.commentId, String(msg.body || ''));
          } else if (msg.type === 'resolve') {
            result = await resolveThread(msg.threadId, !!msg.resolved);
          } else if (msg.type === 'issueComment') {
            result = await issueComment(view.pr, String(msg.body || ''));
          } else if (msg.type === 'viewed') {
            // Viewed is private to you and has no line numbers, so a local copy that differs from GitHub does not matter here.
            if (!details || !wholePr()) result = { ok: false, error: 'Viewed is only synced when the whole pull request is shown against its own target.' };
            else result = await setViewed(details.id, String(msg.path || ''), !!msg.viewed);
            if (log) log.appendLine(`viewed ${msg.viewed ? 'on' : 'off'} ${msg.path}: ${result.ok ? 'ok' : result.error}`);
          } else {
            result = await submitReview(root, view.pr, commit, head, msg.event, String(msg.body || ''), msg.comments);
            if (result.ok) await workspaceState.update(pendingKey, []);
          }
        } catch (e) {
          result = { ok: false, error: `Not sent: ${e.message || e}` };
        }
        panel.webview.postMessage({ id: msg.id, ...result });
      } else if (msg.type === 'pending' && Array.isArray(msg.value)) {
        await workspaceState.update(pendingKey, msg.value);
      } else if (msg.type === 'reload') {
        await withProgress('reloading', async () => {
          if (view.pr) {
            if (view.pr.fetch) await run('git', ['fetch', '--quiet', 'origin', ...view.pr.fetch], root).catch(() => {});
            const latest = await prHead(view.pr).catch(() => '');
            if (latest) view.pr.headOid = latest;
            if (!head && !undo) note = 'GitHub has newer commits than your copy of this branch. Pull to include them.';
          }
          notified = false;
          await render();
        });
      } else if (msg.type === 'notInReport') {
        vscode.window.showInformationMessage(`PR Flow: line ${msg.line} of ${path.basename(String(msg.file))} is not part of this change.`);
      } else if (msg.type === 'reviewed' && msg.value && typeof msg.value === 'object') {
        await workspaceState.update(ticksKey(), msg.value);
      } else if (msg.type === 'copy') {
        const markdown = await withProgress('preparing the summary', () => analyse('markdown'));
        await vscode.env.clipboard.writeText(markdown);
        vscode.window.showInformationMessage('PR Flow: summary copied as Markdown.');
      } else if (msg.type === 'diff' && typeof msg.file === 'string') {
        if (since && details && details.lastReview) await openDiff(root, details.lastReview.oid, head, msg.file, Number(msg.line) || 1, true);
        else await openDiff(root, base, head, msg.file, Number(msg.line) || 1);
      } else if ((msg.type === 'runTests' || msg.type === 'copyTests') && Array.isArray(msg.files)) {
        if (msg.type === 'runTests') {
          await runTests(root, msg.files, head ? (view.pr ? `pull request #${view.pr.number}` : head) : '');
        } else {
          const { command } = testCommand(root, msg.files);
          if (!command) throw new Error('Could not work out how to run these tests. Set "prflow.testCommand" in settings, with {files} where the files go.');
          await vscode.env.clipboard.writeText(command);
          vscode.window.showInformationMessage('PR Flow: test command copied.');
        }
      } else if (msg.type === 'open' && typeof msg.file === 'string') {
        const file = path.resolve(root, msg.file);
        if (!file.startsWith(root + path.sep) || !fs.existsSync(file)) {
          vscode.window.showWarningMessage(`PR Flow: ${msg.file} is not in the checked-out branch.`);
          return;
        }
        const line = Math.max(0, (Number(msg.line) || 1) - 1);
        const doc = await vscode.workspace.openTextDocument(file);
        const editor = await vscode.window.showTextDocument(doc, { viewColumn: vscode.ViewColumn.Beside, preserveFocus: false });
        const pos = new vscode.Position(Math.min(line, doc.lineCount - 1), 0);
        editor.selection = new vscode.Selection(pos, pos);
        editor.revealRange(new vscode.Range(pos, pos), vscode.TextEditorRevealType.InCenter);
      }
    } catch (e) {
      vscode.window.showErrorMessage(`PR Flow: ${e.message || e}`);
      // Re-enable the bar's buttons, which disable themselves when pressed.
      render().catch(() => {});
    }
  });

  // Loaded last, so the page's messages are heard from its first look on, while exact links are still coming.
  try {
    await render();
  } catch (e) {
    panel.dispose();
    throw e;
  }
}

const SEEN_KEY = 'prflow.seen';
const seenId = (owner, repo, number) => `${owner}/${repo}#${number}`.toLowerCase();
let prList = null;
/** Remember which commit of a pull request you last had a report open for. */
async function markSeen(pr) {
  const seen = { ...workspaceState.get(SEEN_KEY, {}) };
  const id = seenId(pr.owner, pr.repo, pr.number);
  const changed = workspaceState.get(CHANGED_KEY, {});
  if (changed[id]) {
    const rest = { ...changed };
    delete rest[id];
    await workspaceState.update(CHANGED_KEY, rest);
    if (prList) prList.refresh();
  }
  if (seen[id] === pr.headOid) return;
  seen[id] = pr.headOid;
  await workspaceState.update(SEEN_KEY, seen);
  if (prList) prList.refresh();
}

/** After a reload or crash mid-review, offer the way back that the closed report panel held. */
async function offerReturn() {
  const undo = workspaceState.get(RETURN_KEY);
  if (!undo) return;
  let root;
  try {
    root = await repoRoot();
  } catch {
    return;
  }
  const current = (await run('git', ['rev-parse', '--abbrev-ref', 'HEAD'], root)).trim();
  if (current !== (undo.to || 'HEAD')) {
    // Already back on a branch by other means; just forget the bookmark.
    await workspaceState.update(RETURN_KEY, undefined);
    if (undo.stash && log) log.appendLine(`note: changes stashed before reviewing #${undo.number} may still be in "git stash list"`);
    return;
  }
  const answer = await vscode.window.showInformationMessage(
    `PR Flow: you are still on ${undo.to || 'the review checkout'} for reviewing #${undo.number}.`, `Return to ${undo.label}`, 'Stay here');
  if (answer === `Return to ${undo.label}`) await reviewReturn(root, undo);
}

/** Fetch what is missing or stale of a pull request's two branches. */
async function fetchPrRefs(root, owner, repo, pr) {
  // Fetch only what is missing or stale: GitHub already told us which commits the PR points at.
  const sameRepo = pr.headRepository && pr.headRepository.nameWithOwner.toLowerCase() === `${owner}/${repo}`.toLowerCase();
  const head = sameRepo ? `origin/${pr.headRefName}` : `refs/prflow/pr-${pr.number}`;
  const headRef = sameRepo ? `refs/remotes/origin/${pr.headRefName}` : head;
  const baseRef = `refs/remotes/origin/${pr.baseRefName}`;
  const localSha = async ref => {
    try {
      return (await run('git', ['rev-parse', '--verify', '--quiet', ref], root)).trim();
    } catch {
      return '';
    }
  };
  const specs = [];
  if ((await localSha(headRef)) !== pr.headRefOid) {
    specs.push(sameRepo ? `+refs/heads/${pr.headRefName}:${headRef}` : `+refs/pull/${pr.number}/head:${head}`);
  }
  if ((await localSha(baseRef)) !== pr.baseRefOid) specs.push(`+refs/heads/${pr.baseRefName}:${baseRef}`);
  if (specs.length) {
    await vscode.window.withProgress({ location: vscode.ProgressLocation.Notification, title: `PR Flow: fetching #${pr.number}` },
      () => timed(`git fetch (${specs.length} branch${specs.length === 1 ? '' : 'es'})`, () => run('git', ['fetch', '--quiet', 'origin', ...specs], root)));
  } else if (log) {
    log.appendLine(`${new Date().toLocaleTimeString()}  git fetch: skipped, both branches are up to date`);
  }
  return { sameRepo, head, headRef, baseRef, localSha };
}

// Pull requests being opened right now. A second click on one waits for that load instead of starting another.
const opening = new Map();
function openPr(root, owner, repo, pr) {
  const key = `${root}#${pr.number}`;
  if (!opening.has(key)) opening.set(key, openPrNow(root, owner, repo, pr).finally(() => opening.delete(key)));
  return opening.get(key);
}

async function openPrNow(root, owner, repo, pr) {
  const { sameRepo, head, headRef, baseRef, localSha } = await fetchPrRefs(root, owner, repo, pr);

  let base = `origin/${pr.baseRefName}`;
  if (vscode.workspace.getConfiguration('prflow').get('alwaysAskBase', false)) {
    base = await pickBase(root, base, 'PR target');
    if (!base) return;
  }
  // When you are on the PR's branch (or at its commit), analyse the files on disk: the editor
  // can then resolve references exactly, and line links match what opens.
  let target = head, note = '';
  let branch = '';
  try {
    branch = (await run('git', ['rev-parse', '--abbrev-ref', 'HEAD'], root)).trim();
  } catch { /* unborn HEAD */ }
  const atCommit = (await localSha('HEAD')) === pr.headRefOid;
  const onBranch = sameRepo && branch === pr.headRefName;
  if (atCommit || onBranch) {
    target = null;
    const notes = [];
    if (!atCommit) {
      // Same branch name, different commit: local work not pushed, or pushes not pulled.
      let ahead = 0, behind = 0;
      try {
        [ahead, behind] = (await run('git', ['rev-list', '--left-right', '--count', `HEAD...${headRef}`], root)).trim().split(/\s+/).map(Number);
      } catch { /* leave both at 0 */ }
      const parts = [];
      if (ahead) parts.push(`${ahead} commit${ahead === 1 ? '' : 's'} ahead of`);
      if (behind) parts.push(`${behind} commit${behind === 1 ? '' : 's'} behind`);
      notes.push(`Showing your local copy of this branch${parts.length ? `, which is ${parts.join(' and ')} the pull request on GitHub` : ''}.`);
    }
    let dirty = '';
    try {
      dirty = (await run('git', ['status', '--porcelain', '--untracked-files=no'], root)).trim();
    } catch { /* treat as clean */ }
    if (dirty) notes.push('Includes your uncommitted changes.');
    note = notes.join(' ');
  } else if (log) {
    log.appendLine(`#${pr.number} is not the checked-out branch, so references are matched by name`);
  }
  await vscode.window.withProgress({ location: vscode.ProgressLocation.Notification, title: `PR Flow: analysing #${pr.number}` },
    () => showReport({
      root, title: `PR #${pr.number} flow`, key: `pr-${pr.number}`, prUrl: pr.url, base, head: target, defaultNote: 'PR target', note,
      pr: {
        owner, repo, number: pr.number, url: pr.url, headOid: pr.headRefOid,
        fetch: [sameRepo ? `+refs/heads/${pr.headRefName}:${headRef}` : `+refs/pull/${pr.number}/head:${head}`, `+refs/heads/${pr.baseRefName}:${baseRef}`],
      },
      branch: pr.headRefName, ticketHint: `${pr.headRefName} ${pr.title}`, prBody: pr.body || '',
      review: target ? { number: pr.number, ref: headRef, branch: sameRepo ? pr.headRefName : '' } : null,
    }));
}

/** Sidebar: switch to a pull request's branch (stashing your changes), then show its report with exact links. */
async function switchToPr(item) {
  if (!item || !item.prArgs) return;
  const [root, owner, repo, pr] = item.prArgs;
  const { sameRepo, headRef } = await fetchPrRefs(root, owner, repo, pr);
  const done = await reviewCheckout(root, { number: pr.number, ref: headRef, branch: sameRepo ? pr.headRefName : '' });
  if (!done) return;
  if (prList) prList.refresh();
  await openPr(root, owner, repo, pr);
}

async function reviewPr() {
  const root = await repoRoot();
  const { owner, repo } = await githubRepo(root);
  const pr = await pickPr(owner, repo);
  if (pr) await openPr(root, owner, repo, pr);
}

/** Sidebar: pull requests grouped by why they matter to you. */
// ---- Review state of your own pull requests: shown in the sidebar, announced when it changes.
const DECISIONS_KEY = 'prflow.myDecisions', CHANGED_KEY = 'prflow.decisionChanged';
const REVIEW_LABEL = { APPROVED: 'approved', CHANGES_REQUESTED: 'changes requested', REVIEW_REQUIRED: 'waiting for review' };
const CHECKS_LABEL = { SUCCESS: 'checks passing', FAILURE: 'checks failing', ERROR: 'checks failing', PENDING: 'checks running', EXPECTED: 'checks running' };
const checksOf = pr => {
  const c = pr.commits && pr.commits.nodes && pr.commits.nodes[0];
  return (c && c.commit && c.commit.statusCheckRollup && c.commit.statusCheckRollup.state) || '';
};
const reviewersWith = (pr, state) =>
  [...new Set(((pr.latestReviews && pr.latestReviews.nodes) || []).filter(r => r && r.state === state && r.author).map(r => r.author.login))];
// GitHub gives an overall decision only when the repository requires reviews; otherwise go by the reviewers' latest reviews.
const decisionOf = pr => pr.reviewDecision
  || (reviewersWith(pr, 'CHANGES_REQUESTED').length ? 'CHANGES_REQUESTED' : reviewersWith(pr, 'APPROVED').length ? 'APPROVED' : 'REVIEW_REQUIRED');

class PrList {
  constructor() {
    this.showAll = false;
    this.emitter = new vscode.EventEmitter();
    this.onDidChangeTreeData = this.emitter.event;
    this.view = null;
  }
  refresh() {
    this.emitter.fire();
  }
  setState(state) {
    vscode.commands.executeCommand('setContext', 'prflow.state', state);
    if (this.view) this.view.description = this.showAll ? 'all open' : 'mine';
  }
  /** Number on the activity-bar icon: pull requests waiting for your review. */
  setBadge(count) {
    if (this.view) this.view.badge = count ? { value: count, tooltip: `${count} pull request${count === 1 ? '' : 's'} awaiting your review` } : undefined;
  }
  /** Count without the list having to be open. Leaves the badge alone when GitHub cannot be asked. */
  async updateBadge() {
    try {
      const root = await repoRoot();
      const repo = await githubRepo(root);
      const [awaiting, mine] = await Promise.all([
        fetchPrs(repo.owner, repo.repo, 'review-requested:@me', false),
        fetchPrs(repo.owner, repo.repo, 'author:@me', false),
      ]);
      this.setBadge(awaiting ? awaiting.length : 0);
      if (mine) await this.noticeMine(root, repo, mine);
    } catch { /* no repository open, or offline */ }
  }
  /**
   * Compare your pull requests' review decisions with the last check, and say when one was approved or had
   * changes requested. A pull request seen for the first time is only recorded, so nothing is announced on install.
   */
  async noticeMine(root, repo, prs) {
    const known = { ...workspaceState.get(DECISIONS_KEY, {}) }, changed = { ...workspaceState.get(CHANGED_KEY, {}) };
    let any = false;
    for (const pr of prs) {
      const id = seenId(repo.owner, repo.repo, pr.number), now = pr.isDraft ? '' : decisionOf(pr);
      if (id in known && known[id] !== now && (now === 'APPROVED' || now === 'CHANGES_REQUESTED')) {
        changed[id] = now;
        any = true;
        this.announce(root, repo, pr, now);
      }
      known[id] = now;
    }
    await workspaceState.update(DECISIONS_KEY, known);
    await workspaceState.update(CHANGED_KEY, changed);
    if (any) this.refresh();
  }
  async announce(root, repo, pr, decision) {
    const who = reviewersWith(pr, decision), by = who.length ? ` by ${who.join(', ')}` : '';
    const name = `#${pr.number} ${pr.title}`;
    // Approved pull requests are merged on GitHub, so that is the first choice offered.
    const pick = decision === 'APPROVED'
      ? await vscode.window.showInformationMessage(`PR Flow: ${name} was approved${by}.`, 'Open on GitHub', 'Show flow')
      : await vscode.window.showWarningMessage(`PR Flow: changes were requested on ${name}${by}.`, 'Show flow', 'Open on GitHub');
    if (pick === 'Open on GitHub') await vscode.env.openExternal(vscode.Uri.parse(pr.url));
    else if (pick === 'Show flow') await vscode.commands.executeCommand('prflow.openPr', root, repo.owner, repo.repo, pr);
  }
  getTreeItem(item) {
    return item;
  }
  prItem(root, repo, pr, branch = '', mine = false) {
    const item = new vscode.TreeItem(`#${pr.number} ${pr.title}`);
    // The switch icon shows on pull requests whose branch you are not on; Open on GitHub on approved ones.
    item.contextValue = (pr.headRefName === branch ? 'pr-current' : 'pr') + (!pr.isDraft && decisionOf(pr) === 'APPROVED' ? '-approved' : '');
    item.prArgs = [root, repo.owner, repo.repo, pr];
    // Opened here before, and the pull request has moved on since.
    const seen = workspaceState.get(SEEN_KEY, {})[seenId(repo.owner, repo.repo, pr.number)];
    const moved = !!seen && seen !== pr.headRefOid;
    item.description = `${moved ? 'new commits · ' : ''}${pr.headRefName} → ${pr.baseRefName}`;
    item.tooltip = `${pr.title}\n${pr.author ? pr.author.login : 'unknown'}${pr.isDraft ? ' · draft' : ''}${moved ? '\nNew commits since you last opened it here' : ''}\n${pr.url}`;
    item.iconPath = new vscode.ThemeIcon(pr.isDraft ? 'git-pull-request-draft' : 'git-pull-request', moved ? new vscode.ThemeColor('charts.yellow') : undefined);
    if (mine && !pr.isDraft) {
      // Your own: how its review and checks stand, marked while a change of decision is unopened.
      const decision = decisionOf(pr), checks = CHECKS_LABEL[checksOf(pr)] || '';
      const fresh = !!workspaceState.get(CHANGED_KEY, {})[seenId(repo.owner, repo.repo, pr.number)];
      const state = [REVIEW_LABEL[decision], checks].filter(Boolean).join(' · ');
      if (state) item.description = `${fresh ? '● ' : ''}${state} · ${item.description}`;
      // Approved, changes asked for, or still waiting for a review: each has its own icon.
      item.iconPath = decision === 'APPROVED' ? new vscode.ThemeIcon('pass', new vscode.ThemeColor('charts.green'))
        : decision === 'CHANGES_REQUESTED' ? new vscode.ThemeIcon('error', new vscode.ThemeColor('charts.red'))
        : new vscode.ThemeIcon('clock', new vscode.ThemeColor('charts.yellow'));
      const approvers = reviewersWith(pr, 'APPROVED'), askers = reviewersWith(pr, 'CHANGES_REQUESTED');
      item.tooltip += `${state ? `\n${state}` : ''}${approvers.length ? `\nApproved by ${approvers.join(', ')}` : ''}${askers.length ? `\nChanges requested by ${askers.join(', ')}` : ''}${decision === 'APPROVED' ? '\nMerge it on GitHub.' : ''}`;
    }
    item.command = { command: 'prflow.openPr', title: 'Show flow', arguments: [root, repo.owner, repo.repo, pr] };
    return item;
  }
  async getChildren(element) {
    if (element) return element.children || [];
    let root, repo;
    try {
      root = await repoRoot();
      repo = await githubRepo(root);
    } catch {
      this.setState('noRepo');
      return [];
    }
    let branch = '';
    try {
      branch = (await run('git', ['rev-parse', '--abbrev-ref', 'HEAD'], root)).trim();
    } catch { /* detached or unborn HEAD */ }
    const wanted = [];
    if (branch && branch !== 'HEAD') wanted.push([`Current branch`, `head:${branch}`]);
    if (this.showAll) {
      wanted.push(['All open', '']);
    } else {
      wanted.push(['My pull requests', 'author:@me']);
      wanted.push(['Awaiting my review', 'review-requested:@me']);
      wanted.push(['Already reviewed by me', 'reviewed-by:@me -author:@me']);
    }
    let results;
    try {
      results = await timed('list pull requests', () => Promise.all(wanted.map(([, filter]) => fetchPrs(repo.owner, repo.repo, filter, false))));
    } catch (e) {
      this.setState('error');
      const item = new vscode.TreeItem(`Could not load pull requests: ${e.message || e}`);
      item.iconPath = new vscode.ThemeIcon('warning');
      return [item];
    }
    if (results.some(r => r === null)) {
      this.setState('signedOut');
      return [];
    }
    const groups = [];
    wanted.forEach(([label, filter], i) => {
      // GitHub's head: filter matches by prefix, so keep exact branch matches only.
      const prs = filter.startsWith('head:') ? results[i].filter(pr => pr.headRefName === branch) : results[i];
      if (filter.startsWith('review-requested:')) this.setBadge(prs.length);
      if (!prs.length) return;
      const group = new vscode.TreeItem(label, vscode.TreeItemCollapsibleState.Expanded);
      group.description = String(prs.length);
      group.children = prs.map(pr => this.prItem(root, repo, pr, branch));
      // Your own pull requests: one folder for those ready for review, one for drafts (folded).
      if (filter === 'author:@me') {
        group.children = [['Ready for review', false, 'git-pull-request'], ['Drafts', true, 'git-pull-request-draft']].map(([name, draft, icon]) => {
          const mine = prs.filter(pr => !!pr.isDraft === draft);
          if (!mine.length) return null;
          const folder = new vscode.TreeItem(name, draft ? vscode.TreeItemCollapsibleState.Collapsed : vscode.TreeItemCollapsibleState.Expanded);
          folder.id = `mine-${draft ? 'drafts' : 'ready'}`;
          folder.iconPath = new vscode.ThemeIcon(icon);
          folder.description = String(mine.length);
          folder.children = mine.map(pr => this.prItem(root, repo, pr, branch, true));
          return folder;
        }).filter(Boolean);
      }
      groups.push(group);
    });
    this.setState(groups.length ? 'list' : this.showAll ? 'emptyAll' : 'emptyMine');
    return groups;
  }
}

async function currentBranch() {
  const root = await repoRoot();
  let branch = '';
  try {
    branch = (await run('git', ['rev-parse', '--abbrev-ref', 'HEAD'], root)).trim();
  } catch { /* unborn HEAD */ }
  let base = '';
  try {
    base = (await run('git', ['rev-parse', '--abbrev-ref', 'origin/HEAD'], root)).trim();
  } catch { /* no origin/HEAD recorded */ }
  if (!base || base === 'origin/HEAD' || vscode.workspace.getConfiguration('prflow').get('alwaysAskBase', false)) {
    base = await pickBase(root, base && base !== 'origin/HEAD' ? base : '', 'default branch');
    if (!base) return;
  }
  const key = `${root}#branch`;
  if (!opening.has(key)) {
    opening.set(key, vscode.window.withProgress({ location: vscode.ProgressLocation.Notification, title: 'PR Flow: analysing the working tree' },
      () => showReport({ root, title: 'Branch flow', key: `branch-${branch || 'detached'}`, branch, base, head: null, defaultNote: 'default branch' }))
      .finally(() => opening.delete(key)));
  }
  await opening.get(key);
}

/** From the editor: show the changed symbol under the cursor in the open report. */
async function showSymbol() {
  const editor = vscode.window.activeTextEditor;
  if (!editor || editor.document.uri.scheme !== 'file') return;
  const file = editor.document.uri.fsPath;
  const entry = [...reports].reverse().find(r => file.startsWith(r.root + path.sep));
  if (!entry) {
    vscode.window.showInformationMessage('PR Flow: open a report for this repository first.');
    return;
  }
  entry.panel.reveal(undefined, false);
  entry.panel.webview.postMessage({ type: 'reveal', file: path.relative(entry.root, file).split(path.sep).join('/'), line: editor.selection.active.line + 1 });
}

function guarded(fn) {
  return async () => {
    try {
      await fn();
    } catch (e) {
      vscode.window.showErrorMessage(`PR Flow: ${e.message || e}`);
    }
  };
}

function activate(context) {
  extensionUri = context.extensionUri;
  workspaceState = context.workspaceState;
  log = vscode.window.createOutputChannel('PR Flow');
  context.subscriptions.push(log);
  // Always-visible entry point at the bottom right; the editor toolbar button only shows while a file is open.
  const status = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Right, 100);
  status.text = '$(git-pull-request) PR Flow';
  status.tooltip = 'Show the flow for a pull request awaiting my review';
  status.command = 'prflow.reviewPr';
  status.show();

  const list = prList = new PrList();
  list.view = vscode.window.createTreeView('prflow.prs', { treeDataProvider: list });
  // Keep the count and the list current while the window is in use.
  list.updateBadge();
  const tick = setInterval(() => {
    if (!vscode.window.state.focused) return;
    list.refresh();
    list.updateBadge();
  }, 5 * 60 * 1000);
  context.subscriptions.push({ dispose: () => clearInterval(tick) });
  context.subscriptions.push(status, list.view,
    vscode.commands.registerCommand('prflow.reviewPr', guarded(reviewPr)),
    vscode.commands.registerCommand('prflow.currentBranch', guarded(currentBranch)),
    vscode.commands.registerCommand('prflow.refresh', () => { list.refresh(); list.updateBadge(); }),
    vscode.commands.registerCommand('prflow.showSymbol', guarded(showSymbol)),
    vscode.commands.registerCommand('prflow.toggleAll', () => { list.showAll = !list.showAll; list.refresh(); }),
    vscode.commands.registerCommand('prflow.signIn', guarded(async () => {
      await vscode.authentication.getSession('github', ['repo'], { createIfNone: true });
      list.refresh();
    })),
    vscode.commands.registerCommand('prflow.openOnGitHub', item => item && item.prArgs && vscode.env.openExternal(vscode.Uri.parse(item.prArgs[3].url))),
    vscode.commands.registerCommand('prflow.switchToPr', item => guarded(() => switchToPr(item))()),
    vscode.commands.registerCommand('prflow.openPr', (root, owner, repo, pr) => guarded(() => openPr(root, owner, repo, pr))()),
    vscode.authentication.onDidChangeSessions(e => { if (e.provider.id === 'github') list.refresh(); }));
  guarded(offerReturn)();
}

module.exports = { activate, deactivate() {}, parseRemote, _test: { commentOnLine, submitReview, replyToThread, prDetails, prHead, resolveThread, setViewed, issueComment, testCommand, PrList, markSeen, showReport, ticketKey, ticketLink, prflowPath, setExtensionUri(u) { extensionUri = u; }, editorLinks, runPrflow, reviewCheckout, reviewReturn, setState(s) { workspaceState = s; } } };
