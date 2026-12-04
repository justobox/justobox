/* Mail content is always bound with x-text, never parsed as application markup. */

const INBOX_PAGE_SIZE = 25;
const MAX_INBOX_POSITION = 10_000;
const SENT_PAGE_SIZE = 25;
const INITIAL_RETRY_DELAY_MS = 1_000;
const MAX_RETRY_DELAY_MS = 30_000;
const RETRY_JITTER_MS = 500;

interface Account {
  tenantId: string;
  accountId: string;
}
interface Attachment {
  id: string;
  name: string | null;
  downloadUrl: string;
}
interface MessageBody {
  text: string;
  attachments: Attachment[];
}
interface DeviceSession {
  id: string;
  current: boolean;
  browser: string;
  ip: string;
  lastSeen: string;
}
interface AuthEvent {
  occurredAt: string;
  event: string;
  browser: string;
  ip: string;
}
interface FieldMap {
  [field: string]: unknown;
}

function describeQueue(queue: unknown, enabled: boolean): string {
  if (!isObject(queue)) return '';
  const {
    pendingMessages, maxPendingMessages, pendingBytes, maxPendingBytes,
    oldestPendingSeconds, retryingRecipients, workerRecentlyActive,
  } = queue;
  if (typeof pendingMessages !== 'number' || typeof maxPendingMessages !== 'number' ||
      typeof pendingBytes !== 'number' || typeof maxPendingBytes !== 'number' ||
      typeof retryingRecipients !== 'number' || typeof workerRecentlyActive !== 'boolean') return '';

  if (!enabled && pendingMessages === 0) return '';

  const storage = Math.ceil(100 * pendingBytes / maxPendingBytes);
  const usage = `External queue: ${pendingMessages} of ${maxPendingMessages} messages, ${storage}% of storage used.`;
  const oldest = typeof oldestPendingSeconds === 'number'
    ? ` Oldest queued: ${Math.floor(oldestPendingSeconds / 60)} min.` : '';
  const retries = retryingRecipients > 0 ? ` Recipients awaiting retry: ${retryingRecipients}.` : '';
  const worker = workerRecentlyActive
    ? ' Delivery worker checked in recently.'
    : ' No recent delivery worker activity. External mail can wait in the queue.';
  return ` ${usage}${oldest}${retries}${worker}`;
}

function isObject(value: unknown): value is FieldMap {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}
async function signInFailure(response: Response): Promise<string> {
  switch (response.status) {
    case 401: return 'Check your username and password and try again.';
    case 403: return (await response.text()).trim() || 'Open the configured inbox address to sign in.';
    case 429: return 'Too many sign-in attempts. Try again in five minutes.';
    case 503: return 'Service unavailable. Please retry.';
    default: return 'Sign-in could not be completed. Please retry.';
  }
}

function failureMessage(error: unknown): string {
  return error instanceof Error ? error.message : 'Service unavailable. Please retry.';
}

/** Untrusted server payloads are validated before they reach UI state. */
function parseAccount(value: unknown): Account | null {
  if (!isObject(value)) return null;
  const tenantId: unknown = value['tenantId'], accountId: unknown = value['accountId'];
  return typeof tenantId === 'string' && tenantId.length > 0
      && typeof accountId === 'string' && accountId.length > 0
    ? { tenantId, accountId } : null;
}
function parseInboxQuery(value: unknown): string[] | null {
  if (!isObject(value)) return null;
  const responses: unknown = value['methodResponses'];
  if (!Array.isArray(responses)) return null;
  const response: unknown = responses[0];
  if (!Array.isArray(response) || response[0] !== 'Email/query' || !isObject(response[1])) {
    return null;
  }
  const ids: unknown = response[1]['ids'];
  if (!Array.isArray(ids) || ids.some(id => typeof id !== 'string' || id.length === 0)) return null;
  return ids as string[];
}
function parseAttachment(value: unknown): Attachment | null {
  if (!isObject(value)) return null;
  const id: unknown = value['id'], name: unknown = value['name'],
    downloadUrl: unknown = value['downloadUrl'];
  return typeof id === 'string' && id.length > 0
      && (name === null || typeof name === 'string')
      && typeof downloadUrl === 'string' && downloadUrl.length > 0
    ? { id, name, downloadUrl } : null;
}
function parseMessageBody(value: unknown): MessageBody | null {
  if (!isObject(value) || typeof value['text'] !== 'string') return null;
  const attachments: unknown = value['attachments'];
  if (!Array.isArray(attachments)) return null;
  const parsed: Attachment[] = [];
  for (const item of attachments) {
    const attachment = parseAttachment(item);
    if (!attachment) return null;
    parsed.push(attachment);
  }
  return { text: value['text'], attachments: parsed };
}
function parseDeviceSession(value: unknown): DeviceSession | null {
  if (!isObject(value)) return null;
  const id: unknown = value['id'], current: unknown = value['current'],
    browser: unknown = value['browser'], ip: unknown = value['ip'], lastSeen: unknown = value['lastSeen'];
  return typeof id === 'string' && id.length > 0 && typeof current === 'boolean'
      && typeof browser === 'string' && typeof ip === 'string' && typeof lastSeen === 'string'
    ? { id, current, browser, ip, lastSeen } : null;
}
function parseAuthEvent(value: unknown): AuthEvent | null {
  if (!isObject(value)) return null;
  const occurredAt: unknown = value['occurredAt'], event: unknown = value['event'],
    browser: unknown = value['browser'], ip: unknown = value['ip'];
  return typeof occurredAt === 'string' && typeof event === 'string' && event.length > 0
      && typeof browser === 'string' && typeof ip === 'string'
    ? { occurredAt, event, browser, ip } : null;
}
function parseList<T>(value: unknown, field: string, parseItem: (item: unknown) => T | null): T[] | null {
  if (!isObject(value)) return null;
  const items: unknown = value[field];
  if (!Array.isArray(items)) return null;
  const parsed: T[] = [];
  for (const item of items) {
    const result = parseItem(item);
    if (result === null) return null;
    parsed.push(result);
  }
  return parsed;
}

interface SendOutcome {
  local: number;
  queued: number;
  undo: { id: string; remainingMs: number } | null;
}

function parseSendOutcome(value: unknown): SendOutcome | null {
  if (!isObject(value)) return null;
  const local = value["local"], queued = value["queued"];
  const id = value.sendId, remainingMs = value.undoRemainingMs;
  const undo = typeof id === 'string' && /^[1-9][0-9]*$/.test(id)
      && typeof remainingMs === 'number' && Number.isSafeInteger(remainingMs)
      && remainingMs > 0
    ? { id, remainingMs } : null;
  return typeof local === "number" && Number.isSafeInteger(local) && local >= 0
      && typeof queued === "number" && Number.isSafeInteger(queued) && queued >= 0 && local + queued > 0
    ? { local, queued, undo } : null;
}

type RecipientRole = 'to' | 'cc' | 'bcc';

function recipientAddresses(field: string): string[] {
  return field.trim() ? field.split(',').map(address => address.trim()) : [];
}

interface SentRecipient {
  role: RecipientRole;
  address: string;
  kind: string;
  status: string;
  attempts: number;
}

function undoOutcome(recipients: SentRecipient[]): string {
  const stopped = recipients.filter(recipient => recipient.status === 'cancelled').length;
  const local = recipients.filter(recipient => recipient.kind === 'local').length;
  const handedOff = recipients.filter(recipient => recipient.kind === 'remote' && recipient.status === 'delivered').length;
  const pending = recipients.filter(recipient => recipient.status === 'pending').length;
  return [
    stopped ? `Stopped delivery to ${stopped} recipient${stopped === 1 ? '' : 's'}.` : 'No deliveries stopped.',
    local === 1 ? '1 local delivery remains.' : local > 1 ? `${local} local deliveries remain.` : '',
    handedOff ? `External servers accepted ${handedOff} before Undo.` : '',
    pending ? `${pending} external deliveries are still queued.` : '',
  ].filter(Boolean).join(' ');
}

interface SentItem {
  id: string;
  subject: string;
  sentAt: string;
  recipients: SentRecipient[];
}

function isSentRecipient(value: unknown): value is SentRecipient {
  return isObject(value) && typeof value.address === 'string'
    && (value.role === 'to' || value.role === 'cc' || value.role === 'bcc')
    && typeof value.kind === 'string' && typeof value.status === 'string'
    && typeof value.attempts === 'number';
}

function isSentItem(value: unknown): value is SentItem {
  return isObject(value) && typeof value.id === 'string' && /^[1-9][0-9]*$/.test(value.id)
    && typeof value.subject === 'string' && typeof value.sentAt === 'string'
    && Array.isArray(value.recipients) && value.recipients.every(isSentRecipient);
}

function isCurrentSentResponse(value: unknown, account: Account | null): value is FieldMap {
  return isObject(value) && account !== null
    && value.tenantId === account.tenantId && value.accountId === account.accountId;
}

interface InboxState {
  showSent: boolean;
  loadingSent: boolean;
  sentItems: SentItem[];
  sentStatus: string;
  sentBody: string | null;
  sentSelection: number;
  sentNext: string | null;
  loadSent(before?: string): Promise<void>;
  readSent(id: string): Promise<void>;
  deliveryLabel(recipient: SentRecipient): string;
  account: Account | null;
  status: string;
  connection: string;
  busy: boolean;
  pendingLogout: boolean;
  signingOut: boolean;
  composing: boolean;
  composeReadiness: string;
  readinessRequest: AbortController | null;
  openComposer(): Promise<void>;
  sending: boolean;
  loginKey: string | null;
  sendKey: string | null;
  sendStatus: string;
  undoId: string | null;
  undoBusy: boolean;
  undoTimer: number | null;
  sendPayload: string | null;
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  message: string;
  messages: string[];
  text: string;
  attachments: Attachment[];
  selected: string | null;
  position: number;
  devices: DeviceSession[];
  events: AuthEvent[];
  showSecurity: boolean;
  epoch: number;
  selection: number;
  socket: WebSocket | null;
  retry: number | null;
  retryDelay: number;
  refreshing: boolean;
  refreshAgain: boolean;
  requests: AbortController;
  readonly accountLabel: string;
  readonly messageTitle: string;
  readonly empty: boolean;
  readonly canPrevious: boolean;
  readonly canNext: boolean;
  init(): Promise<void>;
  clearAccount(): void;
  api(path: string, body?: unknown, epoch?: number): Promise<unknown>;
  resetComposer(): void;
  sendMail(): Promise<void>;
  offerUndo(undo: SendOutcome['undo']): void;
  undoSend(): Promise<void>;
  isFailedRecipient(recipient: SentRecipient): boolean;
  hasFailedRecipients(item: SentItem): boolean;
  prepareRetry(item: SentItem, event: Event): Promise<void>;
  signIn(event: Event): Promise<void>;
  signOut(): Promise<void>;
  refresh(): Promise<void>;
  previous(): void;
  next(): void;
  open(id: string): Promise<void>;
  security(): Promise<void>;
  revoke(device: DeviceSession): Promise<void>;
  retryLater(epoch: number, action: () => void): void;
  reconcileConnection(epoch: number): Promise<void>;
  connect(): void;
}

document.addEventListener('alpine:init', () => {
  Alpine.data('inbox', inboxState);
});

/** The factory runs once per component instance; each call returns fresh state. */
function inboxState(): InboxState & ThisType<InboxState> {
  return {
    showSent: false, loadingSent: false, sentItems: [], sentStatus: '',
    sentBody: null, sentSelection: 0, sentNext: null,
    account: null, status: '', connection: '', busy: false, pendingLogout: false, signingOut: false,
    undoId: null, undoBusy: false, undoTimer: null,
    composeReadiness: '', readinessRequest: null, composing: false, sending: false, loginKey: null, sendKey: null, sendStatus: "", sendPayload: null,
    to: "", cc: "", bcc: "", subject: "", message: "",
    messages: [], text: '', attachments: [], selected: null, position: 0,
    devices: [], events: [], showSecurity: false, epoch: 0, selection: 0,
    socket: null, retry: null, retryDelay: INITIAL_RETRY_DELAY_MS, refreshing: false, refreshAgain: false,
    requests: new AbortController(),
    get accountLabel() { return this.account ? `Account ${this.account.accountId}` : ''; },
    get messageTitle() { return this.selected ? `Message ${this.selected}` : 'Select a message'; },
    get empty() { return this.messages.length === 0; },
    get canPrevious() { return this.position > 0; },
    get canNext() { return this.messages.length === INBOX_PAGE_SIZE && this.position < MAX_INBOX_POSITION; },
    async init() {
      const epoch = this.epoch;
      try {
        const account = parseAccount(await this.api('/account', undefined, epoch));
        if (!account || epoch !== this.epoch) return;
        this.account = account; await this.refresh();
        if (epoch === this.epoch) this.connect();
      }
      catch { /* An absent session starts at sign-in. */ }
    },
    clearAccount() {
      this.requests.abort(); this.requests = new AbortController();
      this.resetComposer(); this.offerUndo(null); this.undoBusy = false;
      this.showSent = false; this.loadingSent = false; this.sentItems = [];
      this.sentStatus = ''; this.sentBody = null; this.sentSelection++; this.sentNext = null;
      this.epoch++; this.selection++; this.account = null; this.messages = [];
      this.refreshing = false; this.refreshAgain = false;
      this.text = ''; this.attachments = []; this.selected = null; this.position = 0;
      this.devices = []; this.events = []; this.showSecurity = false; this.connection = '';
      if (this.retry !== null) clearTimeout(this.retry);
      this.retry = null;
      if (this.socket) { this.socket.onclose = null; this.socket.close(); this.socket = null; }
    },
    async api(path, body, epoch) {
      const generation = epoch ?? this.epoch;
      if (generation !== this.epoch) throw new DOMException('Superseded account request', 'AbortError');
      const response = await fetch(path, { method: body === undefined ? 'GET' : 'POST',
        credentials: 'same-origin', cache: 'no-store', signal: this.requests.signal,
        headers: body === undefined ? {} : { 'Content-Type': 'application/json' },
        body: body === undefined ? undefined : JSON.stringify(body) });
      if (!response.ok) {
        if (response.status === 401 && generation === this.epoch && this.account) {
          this.clearAccount(); this.status = 'Session ended. Sign in again.';
        }
        const message = response.status === 401 ? 'Sign-in required or credentials incorrect.' :
          response.status === 429 ? 'Too many sign-in attempts. Try again in five minutes.' :
          response.status === 422 ? 'This message format is not supported.' : 'Service unavailable. Please retry.';
        throw new Error(message);
      }
      return response.json();
    },
    async loadSent(before) {
      if (this.loadingSent) return;
      const epoch = this.epoch;
      this.showSent = true; this.loadingSent = true; this.sentStatus = 'Loading Sent...';
      this.sentBody = null; this.sentSelection++;
      try {
        const page = await this.api(before ? '/sent/before/' + before : '/sent', undefined, epoch);
        if (epoch !== this.epoch) return;
        if (!isCurrentSentResponse(page, this.account) || !Array.isArray(page.sends) || !page.sends.every(isSentItem)) {
          throw new Error('Invalid Sent response');
        }
        this.sentItems = page.sends;
        this.sentNext = page.sends.length === SENT_PAGE_SIZE ? page.sends.at(-1)?.id ?? null : null;
        this.sentStatus = page.sends.length ? '' : 'No sent messages on this page.';
      } catch {
        if (epoch === this.epoch) this.sentStatus = 'Unable to load Sent. Please retry.';
      } finally {
        if (epoch === this.epoch) this.loadingSent = false;
      }
    },
    async readSent(id) {
      const epoch = this.epoch, selection = ++this.sentSelection;
      this.sentBody = null; this.sentStatus = 'Loading message...';
      try {
        const body = await this.api('/sent/message/' + id, undefined, epoch);
        if (epoch !== this.epoch || selection !== this.sentSelection) return;
        if (!isCurrentSentResponse(body, this.account) || typeof body.text !== 'string') {
          throw new Error('Invalid Sent message');
        }
        this.sentBody = body.text; this.sentStatus = '';
      } catch {
        if (epoch === this.epoch && selection === this.sentSelection) {
          this.sentStatus = 'Unable to load this sent message. Refresh Sent and try again.';
        }
      }
    },
    deliveryLabel(recipient) {
      switch (recipient.status) {
        case 'delivered': return recipient.kind === 'local' ? 'Delivered locally' : 'Accepted by relay';
        case 'pending': return recipient.attempts > 0 ? 'Retrying' : 'Queued';
        case 'failed': return 'Failed or expired';
        case 'cancelled': return 'Cancelled';
        default: return 'Status unavailable';
      }
    },
    async openComposer() {
      this.composing = true;
      this.readinessRequest?.abort();
      const request = new AbortController();
      this.readinessRequest = request;
      this.composeReadiness = '';
      try {
        const response = await fetch('/compose/readiness', {
          credentials: 'same-origin', cache: 'no-store', signal: request.signal,
        });
        if (!response.ok) throw new Error('Unable to check external sending availability');
        const status: unknown = await response.json();
        if (request.signal.aborted || !isObject(status)) return;
        const identity = parseAccount(status);
        if (!identity || identity.tenantId !== this.account?.tenantId ||
            identity.accountId !== this.account.accountId) throw new Error('Account changed');
        const { externalQueueEnabled, maxRecipients } = status;
        if (typeof externalQueueEnabled !== 'boolean' || typeof maxRecipients !== 'number') return;
        const limit = `At most ${maxRecipients} addresses per message.`;
        this.composeReadiness = externalQueueEnabled
          ? `This account can queue mail for external delivery. ${limit}`
          : `This account can send to local addresses only. ${limit}`;
        this.composeReadiness += describeQueue(status.queue, externalQueueEnabled);
      } catch {
        if (!request.signal.aborted) {
          this.composeReadiness = 'Could not check external sending availability.';
        }
      }
    },
    resetComposer() {
      this.readinessRequest?.abort();
      this.readinessRequest = null;
      this.composeReadiness = '';
      this.composing = false; this.sending = false; this.sendKey = null; this.sendPayload = null;
      this.sendStatus = ''; this.to = ''; this.cc = ''; this.bcc = ''; this.subject = ''; this.message = '';
    },
    offerUndo(undo) {
      if (this.undoTimer !== null) window.clearTimeout(this.undoTimer);
      this.undoTimer = null;
      this.undoId = null;
      if (!undo) return;
      this.undoId = undo.id;
      this.undoTimer = window.setTimeout(() => this.offerUndo(null), undo.remainingMs);
    },
    async undoSend() {
      const id = this.undoId, epoch = this.epoch;
      if (!id || this.undoBusy) return;
      this.undoBusy = true;
      try {
        const response = await fetch('/compose/undo/' + id, {
          method: 'POST', credentials: 'same-origin', cache: 'no-store', signal: this.requests.signal
        });
        if (!response.ok) throw new Error('Undo unavailable');
        const recipients: unknown = await response.json();
        if (!Array.isArray(recipients) || !recipients.every(isSentRecipient)) throw new Error('Invalid Undo response');
        if (this.epoch !== epoch) return;
        this.offerUndo(null);
        this.sendStatus = undoOutcome(recipients);
        const item = this.sentItems.find(item => item.id === id);
        if (item) item.recipients = recipients;
      } catch {
        if (this.epoch === epoch) this.sendStatus = 'Undo could not be confirmed. Check Sent for delivery status.';
      } finally {
        if (this.epoch === epoch) this.undoBusy = false;
      }
    },
    isFailedRecipient(recipient) {
      return recipient.status === 'failed';
    },
    hasFailedRecipients(item) {
      return item.recipients.some(recipient => this.isFailedRecipient(recipient));
    },
    async prepareRetry(item, event) {
      if (this.composing || this.sending || !(event.target instanceof HTMLFormElement)) return;
      const selected = new FormData(event.target).getAll('recipient');
      const addresses = item.recipients
        .filter(recipient => this.isFailedRecipient(recipient) && selected.includes(recipient.address));
      if (!addresses.length) {
        this.sentStatus = 'Select at least one failed recipient.';
        return;
      }
      const epoch = this.epoch, selection = ++this.sentSelection;
      this.sentStatus = 'Loading message for resend...';
      try {
        const body = await this.api('/sent/message/' + item.id, undefined, epoch);
        if (epoch !== this.epoch || selection !== this.sentSelection) return;
        if (!isCurrentSentResponse(body, this.account) || typeof body.text !== 'string') throw new Error('Invalid Sent message');
        this.sentStatus = '';
        if (this.composing) return;
        this.resetComposer();
        for (const role of ['to', 'cc', 'bcc'] as const) {
          this[role] = addresses.filter(recipient => recipient.role === role)
            .map(recipient => recipient.address).join(', ');
        }
        this.subject = item.subject; this.message = body.text;
        await this.openComposer();
      } catch {
        if (epoch === this.epoch && selection === this.sentSelection) {
          this.sentStatus = 'Unable to load this message. Refresh Sent and try again.';
        }
      }
    },
    async sendMail() {
      if (!this.account || this.sending || this.undoBusy) return;
      const epoch = this.epoch;
      if (!this.sendKey) {
        this.sendPayload = JSON.stringify({
          tenantId: this.account.tenantId, accountId: this.account.accountId,
          recipients: recipientAddresses(this.to),
          cc: recipientAddresses(this.cc),
          bcc: recipientAddresses(this.bcc),
          subject: this.subject, message: this.message
        });
        this.sendKey = Array.from(crypto.getRandomValues(new Uint8Array(16)),
          byte => byte.toString(16).padStart(2, '0')).join('');
      }
      this.sending = true;
      this.sendStatus = 'Submitting message...';
      try {
        const response = await fetch('/compose', {
          method: 'POST', credentials: 'same-origin', cache: 'no-store', signal: this.requests.signal,
          headers: { 'Content-Type': 'application/json', 'Idempotency-Key': this.sendKey ?? '' },
          body: this.sendPayload
        });
        if (epoch !== this.epoch) return;
        if (!response.ok) {
          const detail = await response.text();
          if (epoch !== this.epoch) return;
          if ([400, 409, 413, 415, 422, 429].includes(response.status)) {
            this.sendKey = null; this.sendPayload = null;
            this.sendStatus = detail;
          } else if (response.status === 401) {
            this.sendStatus = 'Your session ended. Copy your message before signing out.';
          } else {
            this.sendStatus = 'Sending could not be confirmed. Retry the same message.';
          }
          return;
        }
        const outcome = parseSendOutcome(await response.json());
        if (epoch !== this.epoch) return;
        if (!outcome) throw new Error("Invalid send response");
        const { local, queued } = outcome;
        this.resetComposer();
        this.offerUndo(outcome.undo);
        this.sendStatus = [local && 'Delivered locally.', queued && 'Queued for external delivery.']
          .filter(Boolean).join(' ');
      } catch {
        if (epoch === this.epoch) this.sendStatus = 'Sending could not be confirmed. Retry the same message.';
      } finally {
        if (epoch === this.epoch) this.sending = false;
      }
    },
    async signIn(event) {
      if (this.busy || this.pendingLogout) return;
      const form = event.target;
      if (!(form instanceof HTMLFormElement)) return;
      const usernameField = form.elements.namedItem('username');
      const passwordField = form.elements.namedItem('password');
      if (!(usernameField instanceof HTMLInputElement) || !(passwordField instanceof HTMLInputElement)) return;
      const username = usernameField.value, password = passwordField.value;
      this.clearAccount(); this.busy = true; this.status = 'Signing in…';
      const epoch = this.epoch;
      try {
        this.loginKey ??= Array.from(crypto.getRandomValues(new Uint8Array(16)),
          byte => byte.toString(16).padStart(2, '0')).join('');
        const response = await fetch('/session', {
          method: 'POST', credentials: 'same-origin', cache: 'no-store', signal: this.requests.signal,
          headers: { 'Content-Type': 'application/json', 'Idempotency-Key': this.loginKey },
          body: JSON.stringify({ username, password }),
        });
        if (epoch !== this.epoch) return;
        if (!response.ok && response.status < 500) {
          this.loginKey = null;
          passwordField.value = '';
        }
        if (!response.ok) throw new Error(await signInFailure(response));
        const account = parseAccount(await this.api('/account', undefined, epoch));
        if (!account) throw new Error('Service unavailable. Please retry.');
        if (epoch !== this.epoch) return;
        this.loginKey = null;
        passwordField.value = '';
        this.account = account; this.status = ''; await this.refresh();
        if (epoch === this.epoch) this.connect();
      } catch (error) { if (epoch === this.epoch) this.status = failureMessage(error); }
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
        const args = { accountId: this.account.accountId, position: this.position, limit: INBOX_PAGE_SIZE };
        const reply = await this.api('/jmap', { using: ['urn:ietf:params:jmap:core', 'urn:ietf:params:jmap:mail'], methodCalls: [['Email/query', args, 'inbox']] }, epoch);
        if (epoch !== this.epoch || position !== this.position) return;
        const ids = parseInboxQuery(reply);
        if (ids === null) throw new Error('Unable to read inbox. Please retry.');
        this.messages = ids; this.status = '';
      } catch (error) { if (epoch === this.epoch) this.status = failureMessage(error); }
      finally {
        if (epoch === this.epoch) {
          this.refreshing = false;
          if (this.refreshAgain) { this.refreshAgain = false; this.refresh(); }
        }
      }
    },
    previous() { if (this.canPrevious) { this.position -= INBOX_PAGE_SIZE; this.refresh(); } },
    next() { if (this.canNext) { this.position += INBOX_PAGE_SIZE; this.refresh(); } },
    async open(id) {
      const epoch = this.epoch, selection = ++this.selection;
      this.selected = id; this.text = ''; this.attachments = []; this.status = 'Loading message…';
      try {
        const body = parseMessageBody(await this.api(`/messages/${id}/body`, undefined, epoch));
        if (body === null) throw new Error('Unable to read this message. Please retry.');
        if (epoch !== this.epoch || selection !== this.selection) return;
        this.text = body.text; this.attachments = body.attachments; this.status = '';
      } catch (error) { if (epoch === this.epoch && selection === this.selection) this.status = failureMessage(error); }
    },
    async security() {
      const epoch = this.epoch;
      try {
        const [sessions, history] = await Promise.all([this.api('/sessions'), this.api('/auth/events')]);
        if (epoch !== this.epoch) return;
        const devices = parseList(sessions, 'sessions', parseDeviceSession);
        const events = parseList(history, 'events', parseAuthEvent);
        if (devices === null || events === null) throw new Error('Unable to read your sessions. Please retry.');
        this.devices = devices; this.events = events; this.showSecurity = true;
      } catch (error) { if (epoch === this.epoch) this.status = failureMessage(error); }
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
      } catch (error) { if (epoch === this.epoch) this.status = failureMessage(error); }
    },
    retryLater(epoch, action) {
      this.retry = setTimeout(() => { if (epoch === this.epoch) action(); }, this.retryDelay + Math.random() * RETRY_JITTER_MS);
      this.retryDelay = Math.min(MAX_RETRY_DELAY_MS, this.retryDelay * 2);
    },
    async reconcileConnection(epoch) {
      try {
        const identity = parseAccount(await this.api('/account', undefined, epoch));
        if (identity === null) throw new Error('Service unavailable. Please retry.');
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
        this.status = failureMessage(error);
        this.retryLater(epoch, () => this.reconcileConnection(epoch));
      }
    },
    connect() {
      if (!this.account || this.socket) return;
      const epoch = this.epoch;
      const socket = new WebSocket(`${location.protocol === 'https:' ? 'wss:' : 'ws:'}//${location.host}/events`);
      this.socket = socket;
      socket.onopen = () => { if (epoch === this.epoch) { this.connection = 'Live updates connected'; this.retryDelay = INITIAL_RETRY_DELAY_MS; this.refresh(); } };
      socket.onmessage = (event: MessageEvent) => {
        const notice: unknown = event.data;
        if (epoch === this.epoch && notice === 'resync') this.refresh();
      };
      socket.onclose = () => {
        if (epoch !== this.epoch) return;
        this.socket = null; this.connection = 'Live updates disconnected. Reconnecting…';
        this.reconcileConnection(epoch);
      };
    }
  };
}
