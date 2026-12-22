// Comments in VS Code's own diff editor, for files opened with "Open diff" from a pull request's report.
// They share the report's review: a comment added here waits in "Your review" there, and the other way round.
const vscode = require('vscode');

class DiffComments {
  constructor() {
    /** Open diffs by the address of their right-hand side: { entry, uri, file, ranges, headOid, threads }. */
    this.watched = new Map();
    /** What each comment thread made here stands for: { kind: 'talk' | 'pending', id, entry }. */
    this.meaning = new WeakMap();
    this.controller = vscode.comments.createCommentController('prflow', 'PR Flow');
    this.controller.options = { prompt: 'Comment on this line', placeHolder: 'Add to your review, or post it now' };
    this.provide();
    const command = (name, fn) => vscode.commands.registerCommand(name, async arg => {
      try {
        await fn(arg);
      } catch (e) {
        vscode.window.showErrorMessage(`PR Flow: ${e.message || e}`);
      }
    });
    this.commands = [
      command('prflow.diffQueue', reply => this.queue(reply)),
      command('prflow.diffPost', reply => this.post(reply)),
      command('prflow.diffReply', reply => this.reply(reply)),
      command('prflow.diffResolve', thread => this.resolve(thread, true)),
      command('prflow.diffReopen', thread => this.resolve(thread, false)),
      command('prflow.diffRemove', thread => this.remove(thread)),
    ];
  }

  /** Only lines the pull request changed can be commented on. Set again after each change, so open editors ask again. */
  provide() {
    this.controller.commentingRangeProvider = {
      provideCommentingRanges: doc => {
        const w = this.watched.get(doc.uri.toString());
        return w ? w.ranges.map(([a, b]) => new vscode.Range(a - 1, 0, b - 1, 0)) : [];
      },
    };
  }

  /** Take comments on `uri`, which shows `file` as the pull request has it. */
  async watch(entry, uri, file, ranges) {
    const key = uri.toString(), old = this.watched.get(key);
    if (old) old.threads.forEach(t => t.dispose());
    this.watched.set(key, { entry, uri, file, ranges, headOid: entry.pr.headOid, threads: [] });
    this.provide();
    this.show(this.watched.get(key));
  }

  /** The report's comments or conversations changed. */
  refresh(entry) {
    for (const w of this.watched.values()) if (w.entry === entry) this.show(w);
  }

  forget(entry) {
    for (const [key, w] of this.watched) {
      if (w.entry !== entry) continue;
      w.threads.forEach(t => t.dispose());
      this.watched.delete(key);
    }
    this.provide();
  }

  show(w) {
    w.threads.forEach(t => t.dispose());
    w.threads = [];
    // Its line numbers are those of the commit the diff was opened for.
    if (w.headOid !== w.entry.pr.headOid) return;
    const add = (first, last, comments, meaning, set) => {
      const thread = this.controller.createCommentThread(w.uri, new vscode.Range(first - 1, 0, last - 1, 0), comments);
      Object.assign(thread, set);
      this.meaning.set(thread, { ...meaning, entry: w.entry });
      w.threads.push(thread);
    };
    const comment = (author, body, label) => ({ author: { name: author }, body: new vscode.MarkdownString(body), mode: vscode.CommentMode.Preview, label });
    // A conversation about an earlier version has no line here; the report shows it.
    for (const t of w.entry.threads().filter(t => t.path === w.file && !t.outdated)) {
      const may = t.resolved ? t.canUnresolve : t.canResolve;
      add(t.startLine || t.line, t.line, t.comments.map(c => comment(c.author, c.body)), { kind: 'talk', id: t.id, replyTo: t.replyTo }, {
        label: t.resolved ? 'Resolved conversation' : 'Conversation',
        contextValue: `talk${may ? (t.resolved ? '-resolved' : '-open') : ''}`,
        canReply: !!t.replyTo,
        state: t.resolved ? vscode.CommentThreadState.Resolved : vscode.CommentThreadState.Unresolved,
        collapsibleState: t.resolved ? vscode.CommentThreadCollapsibleState.Collapsed : vscode.CommentThreadCollapsibleState.Expanded,
      });
    }
    for (const p of w.entry.pending().filter(p => p.file === w.file)) {
      add(p.startLine || p.line, p.line, [comment('You', p.body, 'Waiting')], { kind: 'pending', id: p.id }, {
        label: 'Waiting in your review, not posted yet', contextValue: 'pending', canReply: false,
        collapsibleState: vscode.CommentThreadCollapsibleState.Expanded,
      });
    }
  }

  /** The place a new comment is about. Throws when its line numbers can no longer be trusted. */
  place(thread) {
    const w = this.watched.get(thread.uri.toString());
    if (!w || !thread.range) throw new Error('Open this file again with "Open diff" in the report, then comment.');
    if (w.headOid !== w.entry.pr.headOid) throw new Error('The pull request has moved on since this diff was opened. Open it again from the report.');
    if (vscode.workspace.textDocuments.some(d => d.isDirty && d.uri.toString() === thread.uri.toString())) throw new Error('This file has unsaved changes, so its line numbers may differ from the pull request. Save or undo them first.');
    return { w, first: thread.range.start.line + 1, last: thread.range.end.line + 1 };
  }

  async queue({ thread, text }) {
    if (!text.trim()) return;
    const { w, first, last } = this.place(thread);
    await w.entry.setPending([...w.entry.pending(), { id: String(Date.now()) + Math.random(), file: w.file, line: last, startLine: first, body: text.trim() }]);
    thread.dispose();
    this.refresh(w.entry);
  }

  async post({ thread, text }) {
    if (!text.trim()) return;
    const { w, first, last } = this.place(thread);
    const result = await w.entry.comment(w.file, last, first, text);
    // The box keeps what was typed when it could not be posted.
    if (!result.ok) throw new Error(result.error);
    thread.comments = [{ author: { name: 'You' }, body: new vscode.MarkdownString(text), mode: vscode.CommentMode.Preview, label: 'Posted' }];
    thread.canReply = false;
    thread.contextValue = 'posted';
    w.threads.push(thread);
  }

  async reply({ thread, text }) {
    const m = this.meaning.get(thread);
    if (!m || m.kind !== 'talk' || !text.trim()) return;
    const result = await m.entry.reply(m.replyTo, text);
    if (!result.ok) throw new Error(result.error);
    const talk = m.entry.threads().find(t => t.id === m.id);
    if (talk) talk.comments.push({ author: 'You', at: new Date().toISOString(), body: text.trim(), html: '' });
    this.refresh(m.entry);
  }

  async resolve(thread, resolved) {
    const m = this.meaning.get(thread);
    if (!m || m.kind !== 'talk') return;
    const result = await m.entry.resolve(m.id, resolved);
    if (!result.ok) throw new Error(result.error);
    const talk = m.entry.threads().find(t => t.id === m.id);
    if (talk) talk.resolved = resolved;
    this.refresh(m.entry);
  }

  async remove(thread) {
    const m = this.meaning.get(thread);
    if (!m || m.kind !== 'pending') return;
    await m.entry.setPending(m.entry.pending().filter(p => p.id !== m.id));
    this.refresh(m.entry);
  }

  dispose() {
    this.controller.dispose();
    this.commands.forEach(c => c.dispose());
  }
}

module.exports = { DiffComments };
