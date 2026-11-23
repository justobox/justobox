/* Mail content is always bound with x-text, never parsed as application markup. */
document.addEventListener('alpine:init', () => {
  Alpine.data('inbox', () => ({
    account: null, status: '', connection: '', busy: false, pendingLogout: false, signingOut: false,
    messages: [], text: '', attachments: [], selected: null, position: 0,
    devices: [], events: [], showSecurity: false, epoch: 0, selection: 0,
    socket: null, retry: null, retryDelay: 1000, refreshing: false, refreshAgain: false,
    requests: new AbortController(),
    get accountLabel() { return this.account ? `Account ${this.account.accountId}` : ''; },
    get messageTitle() { return this.selected ? `Message ${this.selected}` : 'Select a message'; },
    get empty() { return this.messages.length === 0; },
    get canPrevious() { return this.position > 0; },
    get canNext() { return this.messages.length === 25 && this.position < 10000; },
    async init() {
      const epoch = this.epoch;
      try {
        const account = await this.api('/account', undefined, epoch);
        if (epoch !== this.epoch) return;
        this.account = account; await this.refresh();
        if (epoch === this.epoch) this.connect();
      }
      catch { /* An absent session starts at sign-in. */ }
    },
    clearAccount() {
      this.requests.abort(); this.requests = new AbortController();
      this.epoch++; this.selection++; this.account = null; this.messages = [];
      this.refreshing = false; this.refreshAgain = false;
      this.text = ''; this.attachments = []; this.selected = null; this.position = 0;
      this.devices = []; this.events = []; this.showSecurity = false; this.connection = '';
      clearTimeout(this.retry); this.retry = null;
      if (this.socket) { this.socket.onclose = null; this.socket.close(); this.socket = null; }
    },
    async api(path, body, epoch = this.epoch) {
      if (epoch !== this.epoch) throw new DOMException('Superseded account request', 'AbortError');
      const response = await fetch(path, { method: body === undefined ? 'GET' : 'POST',
        credentials: 'same-origin', cache: 'no-store', signal: this.requests.signal,
        headers: body === undefined ? {} : { 'Content-Type': 'application/json' },
        body: body === undefined ? undefined : JSON.stringify(body) });
      if (!response.ok) {
        if (response.status === 401 && epoch === this.epoch && path !== '/session') {
          this.clearAccount(); this.status = 'Session ended. Sign in again.';
        }
        const message = response.status === 401 ? 'Sign-in required or credentials incorrect.' :
          response.status === 429 ? 'Too many sign-in attempts. Try again in five minutes.' :
          response.status === 422 ? 'This message format is not supported.' : 'Service unavailable. Please retry.';
        throw new Error(message);
      }
      return response.json();
    },
    async signIn(event) {
      if (this.busy || this.pendingLogout) return;
      const form = event.target;
      const username = form.elements.username.value;
      const password = form.elements.password.value;
      form.elements.password.value = '';
      this.clearAccount(); this.busy = true; this.status = 'Signing in…';
      const epoch = this.epoch;
      try {
        await this.api('/session', { username, password }, epoch);
        const account = await this.api('/account', undefined, epoch);
        if (epoch !== this.epoch) return;
        this.account = account; this.status = ''; await this.refresh();
        if (epoch === this.epoch) this.connect();
      } catch (error) { if (epoch === this.epoch) this.status = error.message; }
      finally { this.busy = false; }
    },
    async signOut() {
      if (this.signingOut) return;
      this.signingOut = true;
      this.clearAccount(); this.pendingLogout = true; this.status = 'Signing out…';
      try { await this.api('/session/logout', {}); this.pendingLogout = false; this.status = 'Signed out.'; }
      catch { this.status = 'Sign-out could not reach the server. Retry sign-out to revoke this session.'; }
      finally { this.signingOut = false; }
    },
    async refresh() {
      if (!this.account) return;
      if (this.refreshing) { this.refreshAgain = true; return; }
      this.refreshing = true; const epoch = this.epoch, position = this.position;
      try {
        const args = { accountId: this.account.accountId, position: this.position, limit: 25 };
        const reply = await this.api('/jmap', { using: ['urn:ietf:params:jmap:core', 'urn:ietf:params:jmap:mail'], methodCalls: [['Email/query', args, 'inbox']] }, epoch);
        if (epoch !== this.epoch || position !== this.position) return;
        const result = reply.methodResponses[0];
        if (result[0] !== 'Email/query') throw new Error('Unable to read inbox. Please retry.');
        this.messages = result[1].ids; this.status = '';
      } catch (error) { if (epoch === this.epoch) this.status = error.message; }
      finally {
        if (epoch === this.epoch) {
          this.refreshing = false;
          if (this.refreshAgain) { this.refreshAgain = false; this.refresh(); }
        }
      }
    },
    previous() { if (this.canPrevious) { this.position -= 25; this.refresh(); } },
    next() { if (this.canNext) { this.position += 25; this.refresh(); } },
    async open(id) {
      const epoch = this.epoch, selection = ++this.selection;
      this.selected = id; this.text = ''; this.attachments = []; this.status = 'Loading message…';
      try {
        const body = await this.api(`/messages/${id}/body`, undefined, epoch);
        if (epoch !== this.epoch || selection !== this.selection) return;
        this.text = body.text; this.attachments = body.attachments; this.status = '';
      } catch (error) { if (epoch === this.epoch && selection === this.selection) this.status = error.message; }
    },
    async security() {
      const epoch = this.epoch;
      try {
        const [devices, events] = await Promise.all([this.api('/sessions'), this.api('/auth/events')]);
        if (epoch !== this.epoch) return;
        this.devices = devices.sessions; this.events = events.events; this.showSecurity = true;
      } catch (error) { if (epoch === this.epoch) this.status = error.message; }
    },
    async revoke(device) {
      if (device.current) { await this.signOut(); return; }
      const epoch = this.epoch;
      try {
        await this.api('/sessions/revoke', { id: device.id }, epoch);
        if (epoch === this.epoch) {
          await this.security();
          if (epoch === this.epoch) this.status = 'Session revoked.';
        }
      } catch (error) { if (epoch === this.epoch) this.status = error.message; }
    },
    retryLater(epoch, action) {
      this.retry = setTimeout(() => { if (epoch === this.epoch) action(); }, this.retryDelay + Math.random() * 500);
      this.retryDelay = Math.min(30000, this.retryDelay * 2);
    },
    async reconcileConnection(epoch) {
      try {
        const identity = await this.api('/account', undefined, epoch);
        if (epoch !== this.epoch) return;
        let current = epoch;
        if (!this.account || identity.tenantId !== this.account.tenantId || identity.accountId !== this.account.accountId) {
          this.clearAccount(); this.account = identity;
          current = this.epoch;
          await this.refresh();
        }
        if (current !== this.epoch) return;
        // No new scoped socket or automatic refresh precedes verified identity.
        this.retryLater(current, () => this.connect());
      } catch (error) {
        if (epoch !== this.epoch) return;
        this.status = error.message;
        this.retryLater(epoch, () => this.reconcileConnection(epoch));
      }
    },
    connect() {
      if (!this.account || this.socket) return;
      const epoch = this.epoch;
      const socket = new WebSocket(`${location.protocol === 'https:' ? 'wss:' : 'ws:'}//${location.host}/events`);
      this.socket = socket;
      socket.onopen = () => { if (epoch === this.epoch) { this.connection = 'Live updates connected'; this.retryDelay = 1000; this.refresh(); } };
      socket.onmessage = (event) => { if (epoch === this.epoch && event.data === 'resync') this.refresh(); };
      socket.onclose = () => {
        if (epoch !== this.epoch) return;
        this.socket = null; this.connection = 'Live updates disconnected. Reconnecting…';
        this.reconcileConnection(epoch);
      };
    }
  }));
});
