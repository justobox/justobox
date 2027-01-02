/* Mail content is always bound with x-text, never parsed as application markup. */

const FOLDER_PAGE_SIZE = 25;
const MAX_FOLDER_POSITION = 10_000;
const SENT_PAGE_SIZE = 25;
const INITIAL_RETRY_DELAY_MS = 1_000;
const MAX_RETRY_DELAY_MS = 30_000;
const RETRY_JITTER_MS = 500;
const MIN_REFRESH_FEEDBACK_MS = 280;
const APP_PASSWORDS = '/settings-data/app-passwords';

interface AppPassword { id: string; name: string }
interface AppPasswordUndo { id: string; revision: string }
interface AppPasswordState {
  items: AppPassword[];
  secret: string;
  undo: AppPasswordUndo | null;
  busy: boolean;
  status: string;
  listRequest: number;
}

function appPasswordState(): AppPasswordState {
  return { items: [], secret: '', undo: null, busy: false, status: '', listRequest: 0 };
}

function parseAppPassword(value: unknown): AppPassword | null {
  if (!isObject(value)) return null;
  const { id, name } = value;
  return typeof id === 'string' && /^[1-9][0-9]{0,18}$/.test(id) && typeof name === 'string'
    ? { id, name } : null;
}

interface AccountScope {
  tenantId: string;
  accountId: string;
}
interface Account extends AccountScope {
  email: string;
  administrator: boolean;
}
interface Attachment {
  id: string;
  name: string | null;
  downloadUrl: string;
}
interface ComposerAttachment {
  id: string;
  key: string;
  file: File;
  state: 'uploading' | 'ready' | 'failed';
  detail: string;
  expiresAt: number;
}
interface AttachmentLimits {
  maxFileBytes: number;
  maxFiles: number;
  maxStagedFiles: number;
  uploadLifetimeSeconds: number;
}

interface RemovedAttachment {
  entry: ComposerAttachment;
  position: number;
}

function requestKey(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)),
    byte => byte.toString(16).padStart(2, '0')).join('');
}

async function attachmentData(file: File): Promise<string> {
  const bytes = new Uint8Array(await file.arrayBuffer());
  const chunks: string[] = [];
  const chunkSize = 3 * 8192;
  for (let offset = 0; offset < bytes.length; offset += chunkSize) {
    chunks.push(btoa(String.fromCharCode(...bytes.subarray(offset, offset + chunkSize))));
  }
  return chunks.join('');
}
interface MessageBody {
  subject: string | null;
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

async function sentFiles(message: string, attachments: Attachment[], signal: AbortSignal): Promise<File[]> {
  const files: File[] = [];
  for (const attachment of attachments) {
    if (!/^\d+$/.test(attachment.id)) throw new Error('Invalid attachment ID');
    const response = await fetch('/sent/message/' + message + '/attachments/' + attachment.id, {
      credentials: 'same-origin', cache: 'no-store', signal,
    });
    if (!response.ok) throw new Error('Unable to download attached file');
    files.push(new File([await response.blob()], attachment.name || 'attachment.bin'));
  }
  return files;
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
function parseAccountScope(value: unknown): AccountScope | null {
  if (!isObject(value)) return null;
  const tenantId: unknown = value['tenantId'], accountId: unknown = value['accountId'];
  return typeof tenantId === 'string' && tenantId.length > 0
      && typeof accountId === 'string' && accountId.length > 0
    ? { tenantId, accountId } : null;
}
function parseAccount(value: unknown): Account | null {
  const scope = parseAccountScope(value);
  return scope && isObject(value) && typeof value.email === 'string' && value.email.length > 0
    ? { ...scope, email: value.email, administrator: value.administrator === true } : null;
}
function parseAttachment(value: unknown): Attachment | null {
  if (!isObject(value)) return null;
  const id: unknown = value['id'], name: unknown = value['name'],
    downloadUrl: unknown = value['downloadUrl'];
  const path = typeof downloadUrl === 'string'
    ? /^\/(?:messages|sent\/message)\/[1-9]\d*\/attachments\/(\d+)$/.exec(downloadUrl)
    : null;
  return typeof id === 'string' && path?.[1] === id
      && (name === null || typeof name === 'string')
      && typeof downloadUrl === 'string'
    ? { id, name, downloadUrl } : null;
}
function parseMessageBody(value: unknown): MessageBody | null {
  if (!isObject(value) || typeof value['text'] !== 'string') return null;
  const parsed = parseAttachments(value.attachments);
  if (!parsed) return null;
  const subject = typeof value.subject === 'string' ? value.subject.trim() : null;
  return { subject, text: value['text'], attachments: parsed };
}
function parseAttachments(value: unknown): Attachment[] | null {
  if (!Array.isArray(value)) return null;
  const parsed: Attachment[] = [];
  for (const item of value) {
    const attachment = parseAttachment(item);
    if (!attachment) return null;
    parsed.push(attachment);
  }
  return parsed;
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
  read: boolean;
  recipients: SentRecipient[];
}

function isSentRecipient(value: unknown): value is SentRecipient {
  return isObject(value) && typeof value.address === 'string'
    && (value.role === 'to' || value.role === 'cc' || value.role === 'bcc')
    && typeof value.kind === 'string' && typeof value.status === 'string'
    && typeof value.attempts === 'number';
}

function isSentItem(value: unknown): value is SentItem {
  return isObject(value) && isLocalMessageId(value.id)
    && typeof value.subject === 'string' && typeof value.sentAt === 'string' && typeof value.read === 'boolean'
    && Array.isArray(value.recipients) && value.recipients.every(isSentRecipient);
}

function isCurrentAccountResponse(value: unknown, account: Account | null): value is FieldMap {
  return isObject(value) && account !== null
    && value.tenantId === account.tenantId && value.accountId === account.accountId;
}

const MAX_SIGN_IN_PASSWORD_BYTES = 1024;

type OriginFolder = 'inbox' | 'sent';
type Folder = OriginFolder | 'archive' | 'spam' | 'trash' | `folder-${string}`;

interface FolderOption { folder: Folder; name: string }
interface MoveCommand { id: string; folder: Folder; revision?: string }
interface MoveView {
  folder: Folder;
  position: number;
  sentBefore?: string;
  selected: string[];
}
interface MoveUndo extends MoveView { commands: MoveCommand[] }
interface MoveResult { message: Placement; previous: Folder }
type FolderAction = ({ action: 'create'; name: string } & AccountScope) | { action: 'delete'; folder: Folder } | { action: 'restore'; folder: Folder; deletion: string };

function isFolder(value: unknown): value is Folder {
  return value === 'inbox' || value === 'sent' || value === 'archive' || value === 'spam' || value === 'trash'
    || (typeof value === 'string' && value.startsWith('folder-') && isLocalMessageId(value.slice(7)));
}

function isFolderOption(value: unknown): value is FolderOption {
  return isObject(value) && isFolder(value.folder) && value.folder.startsWith('folder-')
    && typeof value.name === 'string';
}

function isMoveResult(value: unknown): value is MoveResult {
  return isObject(value) && isPlacement(value.message) && isFolder(value.previous);
}

function isLocalMessageId(value: unknown): value is string {
  return typeof value === 'string' && /^[1-9][0-9]{0,18}$/.test(value)
    && BigInt(value) <= 9223372036854775807n;
}

interface Placement {
  id: string;
  localId: string;
  origin: OriginFolder;
  folder: Folder;
  revision: string;
  read: boolean;
}

function messageId(id: string, origin: OriginFolder): string {
  return (BigInt(id) * 2n - (origin === 'inbox' ? 1n : 0n)).toString();
}

function isMailPath(path: string): boolean {
  if (['/mail', '/mail/inbox', '/mail/sent', '/mail/archive', '/mail/security'].includes(path)) return true;
  if (path.startsWith('/mail/') && isFolder(path.slice(6))) return true;
  const id = /^\/mail\/message\/([1-9][0-9]{0,19})$/.exec(path)?.[1];
  return id !== undefined && BigInt(id) <= 18446744073709551614n;
}

function showSignIn() {
  const path = location.pathname;
  if (path === '/sign-in') return;
  const target = isMailPath(path) ? '?next=' + encodeURIComponent(path) : '';
  history.replaceState(null, '', '/sign-in' + target);
}

function resumeMail() {
  if (location.pathname !== '/sign-in') return;
  const next = new URLSearchParams(location.search).get('next');
  history.replaceState(null, '', next && isMailPath(next) ? next : '/mail/inbox');
}

function isPlacement(value: unknown): value is Placement {
  return isObject(value) && typeof value.id === 'string' && isLocalMessageId(value.localId)
    && (value.origin === 'inbox' || value.origin === 'sent')
    && isFolder(value.folder) && typeof value.read === 'boolean'
    && (value.revision === '0' || isLocalMessageId(value.revision))
    && value.id === messageId(value.localId, value.origin);
}

function isFolderPage(value: unknown, account: Account | null, folder: Folder):
    value is FieldMap & { messages: Placement[]; hasMore: boolean } {
  return isCurrentAccountResponse(value, account) && typeof value.hasMore === 'boolean'
    && Array.isArray(value.messages) && value.messages.every(item => isPlacement(item) && item.folder === folder);
}

function folderDataPath(folder: Folder, position: number): string {
  if (folder === 'inbox') return '/api/v1/mail/messages' + (position ? '?position=' + position : '');
  return '/mail-data/' + folder + (position ? '/' + position : '');
}

interface InboxState {
  showArchive: boolean;
  archiveItems: Placement[];
  folder: Folder;
  customFolders: FolderOption[];
  folderName: string;
  savingFolder: boolean;
  folderListVersion: number;
  readonly canDeleteFolder: boolean;
  readonly folderTitle: string;
  readonly folderListLabel: string;
  readonly destinations: FolderOption[];
  inboxItems: Placement[];
  checkedMessages: string[];
  moveDestination: string;
  moveUndo: MoveUndo | null;
  sentBefore?: string;
  deletedFolder: { folder: Folder; deletion: string } | null;
  readonly selectionLabel: string;
  undoFolderDeletion(): Promise<void>;
  readonly changingRead: boolean;
  pendingReads: string[];
  rawSource: string | null;
  rawTruncated: boolean;
  readonly rawDownloadUrl: string;
  loadingRaw: boolean;
  loadFolders(): Promise<void>;
  saveFolder(action: FolderAction): Promise<boolean>;
  createFolder(): Promise<void>;
  deleteFolder(): Promise<void>;
  checkMessage(id: string, event: Event): void;
  isChecked(id: string): boolean;
  sentMessageId(id: string): string;
  moveSelected(destination?: Folder): Promise<void>;
  trashSelected(): Promise<void>;
  applyMoves(commands: MoveCommand[], undo?: boolean): Promise<MoveResult[] | null>;
  finishMove(message: Placement, navigation: number, status: string): Promise<void>;
  undoMove(): Promise<void>;
  undoMoveShortcut(event: KeyboardEvent): void;
  markSpam(): Promise<void>;
  changeRead(read: boolean): Promise<void>;
  toggleRead(): Promise<void>;
  toggleRaw(): Promise<void>;
  updateMessageRows(message: Placement): void;
  archivePosition: number;
  archiveMore: boolean;
  archiveLoading: boolean;
  readonly canNextArchive: boolean;
  navigation: number;
  currentMessage: Placement | null;
  movingMessage: boolean;
  moveStatus: string;
  readonly moveLabel: string;
  readonly readLabel: string;
  navigateFolder(folder: Folder | 'security', event: MouseEvent): Promise<void>;
  showLocation(reloadFolder?: boolean, view?: MoveView): Promise<void>;
  openMessage(id: string, origin: OriginFolder): Promise<void>;
  moveMessage(): Promise<void>;
  loadArchive(position?: number): Promise<void>;
  pageArchive(direction: number): Promise<void>;
  passwordVisible: boolean;
  togglePassword(): void;
  showSent: boolean;
  loadingSent: boolean;
  sentItems: SentItem[];
  sentStatus: string;
  sentBody: string | null;
  sentAttachments: Attachment[];
  sentSelection: number;
  sentNext: string | null;
  loadSent(before?: string): Promise<void>;
  readSent(placement: Placement): Promise<void>;
  deliveryLabel(recipient: SentRecipient): string;
  account: Account | null;
  status: string;
  busy: boolean;
  pendingLogout: boolean;
  signingOut: boolean;
  composing: boolean;
  composeReadiness: string;
  readinessRequest: AbortController | null;
  openComposer(): Promise<void>;
  attachmentLimits: AttachmentLimits | null;
  composeFiles: ComposerAttachment[];
  removedFiles: RemovedAttachment[];
  removalTimer: number | null;
  restoringFiles: boolean;
  attachmentStatus: string;
  readonly attachmentsPending: boolean;
  chooseFiles(event: Event): Promise<void>;
  dropFiles(event: DragEvent): Promise<void>;
  addFiles(files: File[]): Promise<void>;
  uploadFile(id: string): Promise<void>;
  removeFile(id: string): void;
  undoFileRemoval(): void;
  scheduleRemovalExpiry(): void;
  undoFileShortcut(event: KeyboardEvent): void;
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
  inboxMore: boolean;
  text: string;
  messageSubject: string | null;
  attachments: Attachment[];
  selected: string | null;
  position: number;
  devices: DeviceSession[];
  appPasswords: AppPasswordState;
  appPasswordName: string;
  hideAppPassword(): void;
  loadAppPasswords(): Promise<void>;
  changeAppPassword(action: 'create' | 'revoke' | 'restore', id?: string): Promise<void>;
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
  readonly messageTitle: string;
  readonly messageText: string;
  readonly empty: boolean;
  readonly canPrevious: boolean;
  readonly canNext: boolean;
  init(): Promise<void>;
  clearAccount(): void;
  api(path: string, body?: unknown, epoch?: number): Promise<unknown>;
  recipientFields: Record<'cc' | 'bcc', boolean>;
  revealRecipient(field: 'cc' | 'bcc'): void;
  resetComposer(): void;
  sendMail(): Promise<void>;
  offerUndo(undo: SendOutcome['undo']): void;
  undoSend(): Promise<void>;
  isFailedRecipient(recipient: SentRecipient): boolean;
  hasFailedRecipients(item: SentItem): boolean;
  prepareRetry(item: SentItem, event: Event): Promise<void>;
  signIn(event: Event): Promise<void>;
  signOut(): Promise<void>;
  manualRefreshNavigation: number | null;
  readonly folderRefreshing: boolean;
  refreshFolder(): Promise<void>;
  refresh(): Promise<void>;
  previous(): void;
  next(): void;
  open(placement: Placement): Promise<void>;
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
    folder: 'inbox', customFolders: [], folderName: '', savingFolder: false, folderListVersion: 0,
    deletedFolder: null,
    get selectionLabel() {
      const count = this.checkedMessages.length;
      return count === 1 ? '1 message selected' : `${count} messages selected`;
    },
    inboxItems: [], checkedMessages: [], moveDestination: '', moveUndo: null,
    pendingReads: [], rawSource: null, rawTruncated: false, loadingRaw: false,
    get changingRead() {
      const id = this.currentMessage?.id;
      return id !== undefined && this.pendingReads.includes(id);
    },
    get rawDownloadUrl() {
      return this.currentMessage ? `/api/v1/mail/messages/${this.currentMessage.id}/raw-download` : '';
    },
    get canDeleteFolder() { return this.folder.startsWith('folder-'); },
    get folderTitle() {
      if (this.folder === 'archive') return 'Archive';
      if (this.folder === 'spam') return 'Spam';
      if (this.folder === 'trash') return 'Trash';
      return this.customFolders.find(option => option.folder === this.folder)?.name ?? 'Folder';
    },
    get folderListLabel() {
      return this.folder === 'archive' ? 'Archived messages' : this.folderTitle + ' messages';
    },
    get destinations() {
      return [
        { folder: 'archive', name: 'Archive' },
        { folder: 'spam', name: 'Spam' },
        ...this.customFolders,
      ].filter(option => option.folder !== this.folder) as FolderOption[];
    },
    showArchive: false, archiveItems: [], archivePosition: 0, archiveMore: false, archiveLoading: false,
    get canNextArchive() { return this.archiveMore && this.archivePosition + FOLDER_PAGE_SIZE <= MAX_FOLDER_POSITION; },
    navigation: 0, currentMessage: null, movingMessage: false, moveStatus: '',
    get readLabel() { return this.currentMessage?.read ? 'Mark unread' : 'Mark read'; },
    get moveLabel() {
      const message = this.currentMessage;
      if (message?.folder !== 'archive') return 'Move to Archive';
      return message.origin === 'inbox' ? 'Restore to Inbox' : 'Restore to Sent';
    },
    passwordVisible: false,
    togglePassword() { this.passwordVisible = !this.passwordVisible; },
    showSent: false, loadingSent: false, sentItems: [], sentStatus: '',
    sentBody: null, sentAttachments: [], sentSelection: 0, sentNext: null,
    account: null, status: '', busy: false, pendingLogout: false, signingOut: false,
    undoId: null, undoBusy: false, undoTimer: null,
    composeReadiness: '', readinessRequest: null, composing: false, sending: false, loginKey: null, sendKey: null, sendStatus: "", sendPayload: null,
    attachmentLimits: null, composeFiles: [], removedFiles: [], removalTimer: null, restoringFiles: false, attachmentStatus: '',
    to: "", cc: "", bcc: "", subject: "", message: "",
    recipientFields: { cc: false, bcc: false },
    inboxMore: false, text: '', messageSubject: null, attachments: [], selected: null, position: 0,
    devices: [], events: [], showSecurity: false, appPasswords: appPasswordState(), appPasswordName: '', epoch: 0, selection: 0,
    socket: null, retry: null, retryDelay: INITIAL_RETRY_DELAY_MS, refreshing: false, refreshAgain: false, manualRefreshNavigation: null,
    requests: new AbortController(),
    get messageTitle() {
      const id = this.currentMessage?.id ?? this.selected;
      return this.messageSubject || (id ? `Message ${id}` : 'Select a message');
    },
    get messageText() { return this.showArchive ? this.sentBody ?? this.text : this.text; },
    get empty() { return this.inboxItems.length === 0; },
    get canPrevious() { return this.position > 0; },
    get canNext() { return this.inboxMore && this.position + FOLDER_PAGE_SIZE <= MAX_FOLDER_POSITION; },
    async init() {
      window.addEventListener('popstate', () => {
        if (this.account) { resumeMail(); void this.showLocation(); }
        else showSignIn();
      });
      const epoch = this.epoch;
      try {
        const account = parseAccount(await this.api('/account', undefined, epoch));
        if (epoch !== this.epoch) return;
        if (!account) { showSignIn(); return; }
        resumeMail();
        this.account = account; await this.showLocation();
        if (epoch === this.epoch) this.connect();
      }
      catch { if (epoch === this.epoch) showSignIn(); }
    },
    clearAccount() {
      this.requests.abort(); this.requests = new AbortController();
      this.resetComposer(); this.offerUndo(null); this.undoBusy = false;
      this.showSent = false; this.loadingSent = false; this.sentItems = [];
      this.showArchive = false; this.archiveItems = []; this.archivePosition = 0;
      this.archiveMore = false; this.archiveLoading = false; this.navigation++;
      this.currentMessage = null; this.movingMessage = false; this.moveStatus = '';
      this.folder = 'inbox'; this.customFolders = []; this.folderName = ''; this.savingFolder = false;
      this.inboxItems = []; this.checkedMessages = []; this.moveDestination = ''; this.moveUndo = null;
      this.deletedFolder = null;
      this.folderListVersion++;
      this.pendingReads = []; this.rawSource = null; this.rawTruncated = false; this.loadingRaw = false;
      this.sentStatus = ''; this.sentBody = null; this.sentAttachments = []; this.sentSelection++; this.sentNext = null; this.sentBefore = undefined;
      this.epoch++; this.selection++; this.account = null; this.inboxMore = false;
      this.refreshing = false; this.refreshAgain = false;
      this.text = ''; this.messageSubject = null; this.attachments = []; this.selected = null; this.position = 0;
      this.devices = []; this.events = []; this.showSecurity = false;
      this.appPasswords = appPasswordState();
      this.appPasswordName = '';
      if (this.retry !== null) clearTimeout(this.retry);
      this.retry = null;
      if (this.socket) { this.socket.onclose = null; this.socket.close(); this.socket = null; }
    },
    async api(path, body, epoch) {
      const generation = epoch ?? this.epoch;
      if (generation !== this.epoch) throw new DOMException('Superseded account request', 'AbortError');
      const headers = new Headers(body === undefined ? undefined : { 'Content-Type': 'application/json' });
      if (path.startsWith(APP_PASSWORDS) && this.account) {
        headers.set('X-Justobox-Account-Scope', this.account.tenantId + '/' + this.account.accountId);
      }
      const response = await fetch(path, { method: body === undefined ? 'GET' : 'POST',
        credentials: 'same-origin', cache: 'no-store', signal: this.requests.signal,
        headers,
        body: body === undefined ? undefined : JSON.stringify(body) });
      if (!response.ok) {
        if (response.status === 401 && generation === this.epoch && this.account) {
          this.clearAccount(); showSignIn(); this.status = 'Session ended. Sign in again.';
        }
        if ((path.startsWith('/mail-data/') || path.startsWith(APP_PASSWORDS)) && [400, 403, 404, 409].includes(response.status)) {
          throw new Error((await response.text()).trim());
        }
        const message = response.status === 401 ? 'Sign-in required or credentials incorrect.' :
          response.status === 429 ? 'Too many sign-in attempts. Try again in five minutes.' :
          response.status === 422 ? 'This message format is not supported.' : 'Service unavailable. Please retry.';
        throw new Error(message);
      }
      return response.status === 204 ? null : response.json();
    },
    async navigateFolder(folder, event) {
      if (event.button !== 0 || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
      event.preventDefault();
      const path = '/mail/' + folder;
      if (location.pathname !== path) history.pushState(null, '', path);
      await this.showLocation();
    },
    async showLocation(reloadFolder = true, view) {
      const navigation = ++this.navigation;
      this.selection++; this.sentSelection++;
      this.currentMessage = null; this.selected = null; this.text = ''; this.messageSubject = null; this.attachments = [];
      this.sentBody = null; this.sentAttachments = []; this.moveStatus = ''; this.status = '';
      this.rawSource = null; this.rawTruncated = false; this.loadingRaw = false; this.checkedMessages = []; this.moveDestination = '';
      this.loadingSent = false; this.archiveLoading = false;
      const path = location.pathname;
      this.showSecurity = path === '/mail/security';
      if (this.showSecurity) { await Promise.all([this.security(), this.loadAppPasswords()]); return; }
      this.appPasswords = appPasswordState();
      this.appPasswordName = '';
      const canonical = path.match(/^\/mail\/message\/([1-9][0-9]*)$/);
      const previous = this.folder;
      const target = path.slice(6);
      if (reloadFolder) void this.loadFolders();
      if (path === '/' || path === '/mail') history.replaceState(null, '', '/mail/inbox');
      try {
        const placement = canonical
          ? await this.api('/mail-data/message/' + canonical[1])
          : null;
        if (navigation !== this.navigation) return;
        if (canonical && (!isCurrentAccountResponse(placement, this.account) || !isPlacement(placement)
            || placement.id !== canonical[1])) throw new Error('Message unavailable. Return to a mail folder.');
        const folder = isPlacement(placement) ? placement.folder : isFolder(target) ? target : 'inbox';
        this.folder = folder;
        this.showSent = folder === 'sent';
        this.showArchive = folder !== 'sent' && folder !== 'inbox';
        if (folder !== previous) this.archiveItems = [];
        if (reloadFolder || folder !== previous) {
          if (folder === 'sent') await this.loadSent(view?.sentBefore);
          else if (this.showArchive) await this.loadArchive(view?.position ?? 0);
          else {
            if (view) {
              this.position = view.position;
              this.checkedMessages = [...view.selected];
            }
            await this.refresh();
          }
        }
        if (navigation !== this.navigation || !isPlacement(placement)) return;
        if (placement.origin === 'sent') await this.readSent(placement);
        else await this.open(placement);
      } catch {
        if (navigation !== this.navigation) return;
        this.folder = 'inbox'; this.showSent = false; this.showArchive = false;
        await this.refresh();
        if (navigation === this.navigation) this.moveStatus = 'Message unavailable. Return to a mail folder.';
      }
    },
    async openMessage(id, origin) {
      const path = '/mail/message/' + messageId(id, origin);
      if (location.pathname !== path) history.pushState(null, '', path);
      await this.showLocation(false);
    },
    async loadFolders() {
      if (this.savingFolder) return;
      const epoch = this.epoch, version = ++this.folderListVersion;
      try {
        const reply = await this.api('/mail-data/folders', undefined, epoch);
        if (epoch !== this.epoch || version !== this.folderListVersion) return;
        if (!isCurrentAccountResponse(reply, this.account) || !Array.isArray(reply.folders)
            || !reply.folders.every(isFolderOption)) throw new Error('Unable to load folders. Please retry.');
        this.customFolders = reply.folders;
      } catch {
        if (epoch === this.epoch && version === this.folderListVersion) {
          this.moveStatus = 'Unable to load folders. Refresh mail to retry.';
        }
      }
    },
    async saveFolder(action) {
      if (this.savingFolder) return false;
      const epoch = this.epoch;
      this.savingFolder = true;
      this.folderListVersion++;
      try {
        const reply = await this.api('/mail-data/folders', action, epoch);
        if (epoch !== this.epoch) return false;
        if (!isCurrentAccountResponse(reply, this.account) || !Array.isArray(reply.folders)
            || !reply.folders.every(isFolderOption)) throw new Error('Could not confirm the folder change.');
        if (action.action === 'delete') {
          if (typeof reply.deletion !== 'string') throw new Error('Could not confirm folder deletion.');
          this.deletedFolder = { folder: action.folder, deletion: reply.deletion };
        }
        this.customFolders = reply.folders;
        return true;
      } catch (error) {
        if (epoch === this.epoch) this.moveStatus = failureMessage(error);
        return false;
      } finally {
        if (epoch === this.epoch) this.savingFolder = false;
      }
    },
    async createFolder() {
      const { account } = this;
      if (!account) return;
      if (await this.saveFolder({
        action: 'create', name: this.folderName, tenantId: account.tenantId, accountId: account.accountId,
      })) {
        this.folderName = '';
        this.moveStatus = 'Folder created.';
      }
    },
    async deleteFolder() {
      const folder = this.folder;
      if (this.movingMessage || !this.canDeleteFolder || !await this.saveFolder({ action: 'delete', folder })) return;
      this.moveUndo = null;
      if (this.folder === folder) {
        history.replaceState(null, '', '/mail/inbox');
        await this.showLocation();
      }
      this.moveStatus = 'Folder deleted.';
    },
    async undoFolderDeletion() {
      const deleted = this.deletedFolder;
      if (!deleted || this.movingMessage || !await this.saveFolder({ action: 'restore', ...deleted })) return;
      this.deletedFolder = null;
      this.moveStatus = 'Folder restored.';
    },
    checkMessage(id, event) {
      if (!(event.target instanceof HTMLInputElement)) return;
      if (event.target.checked) {
        if (!this.isChecked(id)) this.checkedMessages.push(id);
      } else {
        this.checkedMessages = this.checkedMessages.filter(item => item !== id);
      }
    },
    isChecked(id) { return this.checkedMessages.includes(id); },
    sentMessageId(id) { return messageId(id, 'sent'); },
    async trashSelected() { await this.moveSelected('trash'); },
    async moveSelected(target) {
      const destination = target ?? this.moveDestination;
      if (!isFolder(destination) && destination !== 'original') return;
      const message = this.currentMessage;
      const ids = this.checkedMessages.length ? [...this.checkedMessages] : message ? [message.id] : [];
      const displayed = [...this.inboxItems, ...this.archiveItems];
      const commands = ids.map(id => {
        const placement = message?.id === id ? message : displayed.find(item => item.id === id);
        return {
          id, revision: placement?.revision,
          folder: destination === 'original' ? BigInt(id) % 2n === 0n ? 'sent' : 'inbox' : destination,
        } satisfies MoveCommand;
      });
      const navigation = this.navigation;
      const moved = await this.applyMoves(commands);
      if (!moved || navigation !== this.navigation) return;
      const current = moved.find(entry => entry.message.id === message?.id)?.message;
      const status = moved.length === 1 ? 'Moved 1 message.' : `Moved ${moved.length} messages.`;
      if (current) await this.finishMove(current, navigation, status);
      else {
        this.checkedMessages = [];
        const reload = this.showLocation();
        const generation = this.navigation;
        await reload;
        if (generation === this.navigation) this.moveStatus = status;
      }
    },
    async applyMoves(commands, undo = false) {
      if (!commands.length || this.movingMessage || this.savingFolder) return null;
      const epoch = this.epoch;
      const source: MoveView = {
        folder: this.folder,
        position: this.showArchive ? this.archivePosition : this.position,
        sentBefore: this.sentBefore,
        selected: this.checkedMessages.filter(id => commands.some(command => command.id === id)),
      };
      this.movingMessage = true;
      try {
        const reply = await this.api('/mail-data/moves', { moves: commands }, epoch);
        if (epoch !== this.epoch) return null;
        if (!isCurrentAccountResponse(reply, this.account) || !Array.isArray(reply.moved)
            || !reply.moved.every(isMoveResult) || reply.moved.length !== commands.length) {
          throw new Error('Could not confirm the move. Refresh mail before trying again.');
        }
        const moved = reply.moved;
        if (!commands.every(command => moved.some(entry =>
              entry.message.id === command.id && entry.message.folder === command.folder))) {
          throw new Error('Could not confirm the move. Refresh mail before trying again.');
        }
        const changes = moved.filter(entry => entry.previous !== entry.message.folder);
        if (!undo && changes.length) this.deletedFolder = null;
        if (undo) this.moveUndo = null;
        else if (changes.length) this.moveUndo = {
          ...source,
          commands: changes.map(entry => ({
            id: entry.message.id, folder: entry.previous, revision: entry.message.revision,
          })),
        };
        return moved;
      } catch (error) {
        if (epoch === this.epoch) this.moveStatus = failureMessage(error);
        return null;
      } finally {
        if (epoch === this.epoch) this.movingMessage = false;
      }
    },
    async moveMessage() {
      const message = this.currentMessage;
      if (!message) return;
      const navigation = this.navigation;
      const folder = message.folder === 'archive' ? message.origin : 'archive';
      const moved = await this.applyMoves([{ id: message.id, folder, revision: message.revision }]);
      const updated = moved?.[0]?.message;
      if (updated) await this.finishMove(updated, navigation,
        folder === 'archive' ? 'Moved to Archive.' : 'Restored to the original folder.');
    },
    async finishMove(message, navigation, status) {
      if (navigation !== this.navigation) return;
      this.currentMessage = message;
      this.folder = message.folder;
      this.showSent = this.folder === 'sent';
      this.showArchive = this.folder !== 'inbox' && !this.showSent;
      this.checkedMessages = [];
      this.moveDestination = '';
      this.rawSource = null;
      if (this.showSent) await this.loadSent();
      else if (this.showArchive) await this.loadArchive(0);
      else await this.refresh();
      if (navigation === this.navigation) this.moveStatus = status;
    },
    async undoMove() {
      const undo = this.moveUndo;
      if (!undo) return;
      const navigation = this.navigation;
      const moved = await this.applyMoves(undo.commands, true);
      if (!moved || navigation !== this.navigation) return;
      const current = moved.find(entry => entry.message.id === this.currentMessage?.id)?.message;
      const path = current && !undo.selected.length && current.folder === undo.folder
        ? '/mail/message/' + current.id : '/mail/' + undo.folder;
      if (location.pathname !== path) history.pushState(null, '', path);
      const reload = this.showLocation(true, undo);
      const generation = this.navigation;
      await reload;
      if (generation !== this.navigation) return;
      const visible = this.showSent ? this.sentItems.map(item => this.sentMessageId(item.id))
        : (this.showArchive ? this.archiveItems : this.inboxItems).map(item => item.id);
      if (this.folder !== 'inbox' && !this.status && (!this.showSent || !this.sentStatus)) {
        this.checkedMessages = undo.selected.filter(id => visible.includes(id));
      }
      this.moveStatus = 'Move undone.';
    },
    undoMoveShortcut(event) {
      if (this.composing || event.defaultPrevented || event.repeat || event.shiftKey || event.altKey
          || !(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 'z') return;
      if (event.target instanceof HTMLElement
          && event.target.closest('input:not([type=checkbox]), textarea, select, [contenteditable]')) return;
      if (this.showSecurity) {
        if (this.appPasswords.undo && !this.appPasswords.busy) {
          event.preventDefault();
          void this.changeAppPassword('restore');
        }
        return;
      }
      if ((!this.moveUndo && !this.deletedFolder) || this.movingMessage || this.savingFolder) return;
      event.preventDefault();
      if (this.deletedFolder) void this.undoFolderDeletion();
      else void this.undoMove();
    },
    async markSpam() {
      const message = this.currentMessage;
      if (!message) return;
      const navigation = this.navigation;
      const folder = message.folder === 'spam' ? message.origin : 'spam';
      const moved = await this.applyMoves([{ id: message.id, folder, revision: message.revision }]);
      const updated = moved?.[0]?.message;
      if (updated) await this.finishMove(updated, navigation, folder === 'spam' ? 'Marked as spam.' : 'Removed from Spam.');
    },
    async toggleRead() {
      if (this.currentMessage) await this.changeRead(!this.currentMessage.read);
    },
    async changeRead(read) {
      const message = this.currentMessage;
      if (!message || this.changingRead) return;
      const epoch = this.epoch, navigation = this.navigation;
      this.pendingReads.push(message.id);
      try {
        const reply = await this.api('/mail-data/read', { id: message.id, read }, epoch);
        if (epoch !== this.epoch) return;
        if (!isCurrentAccountResponse(reply, this.account) || !isPlacement(reply)
            || reply.id !== message.id || reply.read !== read) throw new Error('Could not confirm the read status.');
        if (this.currentMessage?.id === message.id) this.currentMessage = { ...this.currentMessage, read };
        this.updateMessageRows(reply);
      } catch (error) {
        if (epoch === this.epoch && navigation === this.navigation) this.moveStatus = failureMessage(error);
      } finally {
        if (epoch === this.epoch) this.pendingReads = this.pendingReads.filter(id => id !== message.id);
      }
    },
    updateMessageRows(message) {
      const update = (item: Placement) => item.id === message.id ? { ...item, read: message.read } : item;
      this.inboxItems = this.inboxItems.map(update);
      this.archiveItems = this.archiveItems.map(update);
      if (message.origin === 'sent') {
        this.sentItems = this.sentItems.map(item => item.id === message.localId ? { ...item, read: message.read } : item);
      }
    },
    async toggleRaw() {
      if (this.rawSource !== null) { this.rawSource = null; return; }
      const message = this.currentMessage;
      if (!message || this.loadingRaw) return;
      const navigation = this.navigation, epoch = this.epoch;
      this.loadingRaw = true;
      try {
        const reply = await this.api(`/api/v1/mail/messages/${message.id}/raw`, undefined, epoch);
        if (navigation !== this.navigation || epoch !== this.epoch) return;
        if (!isCurrentAccountResponse(reply, this.account) || typeof reply.source !== 'string' || typeof reply.truncated !== 'boolean') {
          throw new Error('Could not load the original message.');
        }
        this.rawSource = reply.source;
        this.rawTruncated = reply.truncated;
      } catch (error) {
        if (navigation === this.navigation && epoch === this.epoch) this.moveStatus = failureMessage(error);
      } finally {
        if (navigation === this.navigation && epoch === this.epoch) this.loadingRaw = false;
      }
    },
    async loadArchive(target) {
      const position = target ?? this.archivePosition;
      if (this.archiveLoading || position < 0 || position > MAX_FOLDER_POSITION) return;
      const navigation = this.navigation, epoch = this.epoch, folder = this.folder;
      this.archiveLoading = true;
      try {
        const page = await this.api(folderDataPath(folder, position), undefined, epoch);
        if (navigation !== this.navigation || folder !== this.folder) return;
        if (!isFolderPage(page, this.account, folder)) throw new Error('Invalid folder page');
        this.archiveItems = page.messages;
        this.checkedMessages = this.checkedMessages.filter(id => page.messages.some(item => item.id === id));
        this.archivePosition = position;
        this.archiveMore = page.hasMore;
      } catch {
        if (navigation === this.navigation) this.status = 'Unable to load this folder. Refresh or choose another folder.';
      } finally {
        if (navigation === this.navigation) this.archiveLoading = false;
      }
    },
    async pageArchive(direction) {
      this.checkedMessages = [];
      await this.loadArchive(this.archivePosition + direction * FOLDER_PAGE_SIZE);
    },
    async loadSent(before) {
      if (this.loadingSent) return;
      const epoch = this.epoch, navigation = this.navigation;
      this.loadingSent = true;
      try {
        const page = await this.api(before ? '/sent/before/' + before : '/sent', undefined, epoch);
        if (epoch !== this.epoch || navigation !== this.navigation) return;
        if (!isCurrentAccountResponse(page, this.account) || !Array.isArray(page.sends) || !page.sends.every(isSentItem)) {
          throw new Error('Invalid Sent response');
        }
        this.sentBefore = before;
        this.sentItems = page.sends;
        this.checkedMessages = this.checkedMessages.filter(id => this.sentItems.some(item => this.sentMessageId(item.id) === id));
        this.sentNext = page.sends.length === SENT_PAGE_SIZE ? page.sends.at(-1)?.id ?? null : null;
        this.sentStatus = page.sends.length ? '' : 'No sent messages on this page.';
      } catch {
        if (epoch === this.epoch && navigation === this.navigation) this.sentStatus = 'Unable to load Sent. Please retry.';
      } finally {
        if (epoch === this.epoch && navigation === this.navigation) this.loadingSent = false;
      }
    },
    async readSent(placement) {
      const epoch = this.epoch, selection = ++this.sentSelection;
      this.currentMessage = null; this.sentBody = null; this.sentAttachments = []; this.sentStatus = '';
      try {
        const body = await this.api('/sent/message/' + placement.localId, undefined, epoch);
        if (epoch !== this.epoch || selection !== this.sentSelection) return;
        if (!isCurrentAccountResponse(body, this.account) || typeof body.text !== 'string') {
          throw new Error('Invalid Sent message');
        }
        const attachments = parseAttachments(body.attachments ?? []);
        if (!attachments) throw new Error('Invalid Sent attachments');
        this.sentBody = body.text; this.sentAttachments = attachments; this.sentStatus = '';
        if (this.showArchive) this.attachments = attachments;
        this.currentMessage = placement;
        if (!placement.read) await this.changeRead(true);
      } catch {
        if (epoch === this.epoch && selection === this.sentSelection && this.showArchive) {
          this.status = 'Unable to load this archived message. Please retry.';
        } else if (epoch === this.epoch && selection === this.sentSelection) {
          this.sentStatus = 'Unable to load this sent message. Refresh Sent and try again.';
        }
      }
    },
    deliveryLabel(recipient) {
      switch (recipient.status) {
        case 'delivered': return recipient.kind === 'local' ? '' : 'Accepted by relay';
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
        const identity = parseAccountScope(status);
        if (!identity || identity.tenantId !== this.account?.tenantId ||
            identity.accountId !== this.account.accountId) throw new Error('Account changed');
        const { externalQueueEnabled } = status;
        const limits = status.attachments;
        this.attachmentLimits = isObject(limits) &&
          typeof limits.maxFileBytes === 'number' && typeof limits.maxFiles === 'number' &&
          typeof limits.maxStagedFiles === 'number' && typeof limits.uploadLifetimeSeconds === 'number'
          ? {
            maxFileBytes: limits.maxFileBytes, maxFiles: limits.maxFiles,
            maxStagedFiles: limits.maxStagedFiles, uploadLifetimeSeconds: limits.uploadLifetimeSeconds,
          } : null;
        if (typeof externalQueueEnabled !== 'boolean') return;
        this.composeReadiness = externalQueueEnabled
          ? 'This account can queue mail for external delivery.'
          : '';
        this.composeReadiness = (this.composeReadiness + describeQueue(status.queue, externalQueueEnabled)).trim();
      } catch {
        if (!request.signal.aborted) {
          this.composeReadiness = 'Could not check external sending availability.';
        }
      }
    },
    revealRecipient(field) {
      this.recipientFields[field] = true;
      void Alpine.nextTick(() => document.getElementById('compose-' + field)?.focus());
    },
    resetComposer() {
      this.recipientFields = { cc: false, bcc: false };
      this.readinessRequest?.abort();
      this.readinessRequest = null;
      this.composeReadiness = '';
      this.attachmentLimits = null; this.composeFiles = []; this.removedFiles = []; this.restoringFiles = false; this.attachmentStatus = '';
      this.scheduleRemovalExpiry();
      this.composing = false; this.sending = false; this.sendKey = null; this.sendPayload = null;
      this.sendStatus = ''; this.to = ''; this.cc = ''; this.bcc = ''; this.subject = ''; this.message = '';
    },
    get attachmentsPending() {
      return this.restoringFiles || this.composeFiles.some(entry => entry.state !== 'ready') ||
        this.removedFiles.some(item => item.entry.state === 'uploading');
    },
    async chooseFiles(event) {
      const input = event.target;
      if (!(input instanceof HTMLInputElement)) return;
      const files = Array.from(input.files ?? []);
      input.value = '';
      await this.addFiles(files);
    },
    async dropFiles(event) {
      await this.addFiles(Array.from(event.dataTransfer?.files ?? []));
    },
    async addFiles(files) {
      const limits = this.attachmentLimits;
      if (!limits || this.sendKey) return;
      this.attachmentStatus = '';
      for (const file of files) {
        if (file.size === 0 || file.size > limits.maxFileBytes) {
          this.attachmentStatus = `Choose a nonempty file up to ${limits.maxFileBytes / 1024} KiB.`;
          continue;
        }
        if (this.composeFiles.length >= limits.maxFiles) {
          this.attachmentStatus = `Attach up to ${limits.maxFiles} files.`;
          break;
        }
        if (this.composeFiles.length + this.removedFiles.length >= limits.maxStagedFiles) {
          this.attachmentStatus = 'This composition has reached its upload limit. Send it or close it and start again.';
          break;
        }
        const id = requestKey();
        const expiresAt = Date.now() + limits.uploadLifetimeSeconds * 1000;
        this.composeFiles.push({ id, key: id, file, state: 'failed', detail: '', expiresAt });
        await this.uploadFile(id);
        if (!this.composing || this.attachmentLimits !== limits) return;
      }
    },
    async uploadFile(id) {
      const entry = this.composeFiles.find(item => item.id === id);
      const account = this.account;
      if (!entry || !account || this.sendKey || entry.state !== 'failed') return;
      const key = entry.key;
      entry.state = 'uploading'; entry.detail = 'Uploading…';
      try {
        const data = await attachmentData(entry.file);
        if (!this.composeFiles.includes(entry) && !this.removedFiles.some(item => item.entry === entry)) return;
        const response = await fetch('/compose/attachments', {
          method: 'POST', credentials: 'same-origin', cache: 'no-store', signal: this.requests.signal,
          headers: { 'Content-Type': 'application/json', 'Idempotency-Key': key },
          body: JSON.stringify({ tenantId: account.tenantId, accountId: account.accountId, filename: entry.file.name, data }),
        });
        if (response.status === 409) {
          entry.key = requestKey();
          entry.expiresAt = Date.now() + (this.attachmentLimits?.uploadLifetimeSeconds ?? 0) * 1000;
          throw new Error('This upload expired or changed. Retry to start a new upload.');
        }
        if (!response.ok) throw new Error(await response.text());
        const uploaded: unknown = await response.json();
        if (!isObject(uploaded) || uploaded.id !== key || uploaded.sizeBytes !== entry.file.size) {
          throw new Error('The upload could not be confirmed.');
        }
        entry.state = 'ready'; entry.detail = 'Attached';
      } catch (error) {
        entry.state = 'failed';
        entry.detail = error instanceof Error ? error.message : 'Upload failed. Retry or remove the file.';
      }
    },
    removeFile(id) {
      if (this.sendKey) return;
      const position = this.composeFiles.findIndex(item => item.id === id);
      const [entry] = position < 0 ? [] : this.composeFiles.splice(position, 1);
      if (!entry) return;
      this.removedFiles.push({ entry, position });
      this.attachmentStatus = `Removed ${entry.file.name}. Undo to restore it before sending.`;
      this.scheduleRemovalExpiry();
      void Alpine.nextTick(() => document.getElementById('undo-file-removal')?.focus());
    },
    undoFileRemoval() {
      if (this.sendKey || this.composeFiles.length >= (this.attachmentLimits?.maxFiles ?? 0)) return;
      this.scheduleRemovalExpiry();
      const removed = this.removedFiles.pop();
      if (!removed) return;
      this.composeFiles.splice(removed.position, 0, removed.entry);
      this.attachmentStatus = `Restored ${removed.entry.file.name}.`;
      this.scheduleRemovalExpiry();
      void Alpine.nextTick(() => document.getElementById('remove-file-' + removed.entry.id)?.focus());
    },
    scheduleRemovalExpiry() {
      if (this.removalTimer !== null) window.clearTimeout(this.removalTimer);
      this.removalTimer = null;
      const now = Date.now();
      this.removedFiles = this.removedFiles.filter(item => item.entry.expiresAt > now);
      if (this.removedFiles.length) {
        const next = Math.min(...this.removedFiles.map(item => item.entry.expiresAt));
        this.removalTimer = window.setTimeout(() => this.scheduleRemovalExpiry(), next - now);
      }
    },
    undoFileShortcut(event) {
      const target = event.target;
      const form = document.getElementById('compose-form');
      if (event.defaultPrevented || (!event.ctrlKey && !event.metaKey) || event.altKey || event.shiftKey ||
          event.key.toLowerCase() !== 'z' || !this.removedFiles.length || this.sendKey || !form ||
          (target instanceof Node && target !== document.body && !form.contains(target)) ||
          (target instanceof HTMLElement && (target.matches('input:not([type=file]), textarea') || target.isContentEditable))) return;
      event.preventDefault();
      this.undoFileRemoval();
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
        if (!isCurrentAccountResponse(body, this.account) || typeof body.text !== 'string') throw new Error('Invalid Sent message');
        const attachments = parseAttachments(body.attachments ?? []);
        if (!attachments) throw new Error('Invalid Sent attachments');
        const files = await sentFiles(item.id, attachments, this.requests.signal);
        if (epoch !== this.epoch || selection !== this.sentSelection || this.composing) return;
        this.sentStatus = '';
        if (this.composing) return;
        this.resetComposer();
        for (const role of ['to', 'cc', 'bcc'] as const) {
          this[role] = addresses.filter(recipient => recipient.role === role)
            .map(recipient => recipient.address).join(', ');
        }
        this.recipientFields = { cc: Boolean(this.cc), bcc: Boolean(this.bcc) };
        this.subject = item.subject; this.message = body.text;
        this.restoringFiles = files.length > 0;
        await this.openComposer();
        if (files.length && !this.attachmentLimits) {
          this.resetComposer();
          this.sentStatus = 'Attachment storage is unavailable. Try resending when it is back.';
          return;
        }
        await this.addFiles(files);
        this.restoringFiles = false;
      } catch {
        if (epoch === this.epoch && selection === this.sentSelection) {
          this.sentStatus = 'Unable to load this message. Refresh Sent and try again.';
        }
      }
    },
    async sendMail() {
      if (!this.account || this.sending || this.undoBusy || this.attachmentsPending) return;
      const epoch = this.epoch;
      if (!this.sendKey) {
        this.sendPayload = JSON.stringify({
          tenantId: this.account.tenantId, accountId: this.account.accountId,
          recipients: recipientAddresses(this.to),
          cc: recipientAddresses(this.cc),
          bcc: recipientAddresses(this.bcc),
          subject: this.subject, message: this.message,
          attachmentIds: this.composeFiles.map(entry => entry.key),
          discardAttachmentIds: this.removedFiles.map(item => item.entry.key),
        });
        this.sendKey = requestKey();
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
      if (new TextEncoder().encode(password).length > MAX_SIGN_IN_PASSWORD_BYTES) {
        this.status = 'Use a password of at most 1,024 bytes.';
        passwordField.focus();
        return;
      }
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
          this.passwordVisible = false;
        }
        if (!response.ok) throw new Error(await signInFailure(response));
        const account = parseAccount(await this.api('/account', undefined, epoch));
        if (!account) throw new Error('Service unavailable. Please retry.');
        if (epoch !== this.epoch) return;
        this.loginKey = null;
        passwordField.value = '';
        this.passwordVisible = false;
        resumeMail();
        this.account = account; this.status = ''; await this.showLocation();
        if (epoch === this.epoch) this.connect();
      } catch (error) { if (epoch === this.epoch) this.status = failureMessage(error); }
      finally { this.busy = false; }
    },
    async signOut() {
      if (this.signingOut) return;
      this.signingOut = true;
      this.clearAccount(); this.pendingLogout = true; this.status = 'Signing out…';
      try {
        await this.api('/session/logout', {});
        history.replaceState(null, '', '/sign-in');
        this.pendingLogout = false; this.status = 'Signed out.';
      }
      catch { this.status = 'Sign-out could not reach the server. Retry sign-out to revoke this session.'; }
      finally { this.signingOut = false; }
    },
    get folderRefreshing() {
      if (this.manualRefreshNavigation === this.navigation) return true;
      if (this.showSent) return this.loadingSent;
      if (this.showArchive) return this.archiveLoading;
      return this.refreshing;
    },
    async refreshFolder() {
      if (this.folderRefreshing) return;
      const navigation = this.navigation;
      this.manualRefreshNavigation = navigation;
      const minimum = new Promise<void>(resolve => setTimeout(resolve, MIN_REFRESH_FEEDBACK_MS));
      try {
        void this.loadFolders();
        if (this.showSent) await this.loadSent();
        else if (this.showArchive) await this.loadArchive();
        else await this.refresh();
      } finally {
        await minimum;
        if (this.manualRefreshNavigation === navigation) this.manualRefreshNavigation = null;
      }
    },
    async refresh() {
      if (!this.account || this.showSecurity) return;
      if (this.refreshing) { this.refreshAgain = true; return; }
      this.refreshing = true; const epoch = this.epoch, position = this.position, navigation = this.navigation;
      try {
        const reply = await this.api(folderDataPath('inbox', position), undefined, epoch);
        if (epoch !== this.epoch || position !== this.position || navigation !== this.navigation) return;
        if (!isFolderPage(reply, this.account, 'inbox')) throw new Error('Unable to read inbox. Please retry.');
        this.inboxItems = reply.messages;
        if (this.folder === 'inbox') {
          this.checkedMessages = this.checkedMessages.filter(id => reply.messages.some(item => item.id === id));
        }
        this.inboxMore = reply.hasMore;
        if (!this.showSecurity) this.status = '';
      } catch (error) {
        if (epoch === this.epoch && navigation === this.navigation && !this.showSecurity) this.status = failureMessage(error);
      }
      finally {
        if (epoch === this.epoch) {
          this.refreshing = false;
          if (this.refreshAgain) { this.refreshAgain = false; this.refresh(); }
        }
      }
    },
    previous() { if (this.canPrevious) { this.checkedMessages = []; this.position -= FOLDER_PAGE_SIZE; this.refresh(); } },
    next() { if (this.canNext) { this.checkedMessages = []; this.position += FOLDER_PAGE_SIZE; this.refresh(); } },
    async open(placement) {
      const id = placement.localId;
      const epoch = this.epoch, selection = ++this.selection;
      this.currentMessage = null;
      this.selected = id; this.text = ''; this.messageSubject = null; this.attachments = []; this.status = '';
      try {
        const body = parseMessageBody(await this.api(`/api/v1/mail/messages/${placement.id}/body`, undefined, epoch));
        if (body === null) throw new Error('Unable to read this message. Please retry.');
        if (epoch !== this.epoch || selection !== this.selection) return;
        this.text = body.text; this.messageSubject = body.subject; this.attachments = body.attachments; this.status = '';
        this.currentMessage = placement;
        if (!placement.read) await this.changeRead(true);
      } catch (error) { if (epoch === this.epoch && selection === this.selection) this.status = failureMessage(error); }
    },
    async loadAppPasswords() {
      const state = this.appPasswords, navigation = this.navigation;
      const request = ++state.listRequest;
      const current = () => state === this.appPasswords && navigation === this.navigation && request === state.listRequest;
      try {
        const reply = await this.api(APP_PASSWORDS);
        if (!current()) return;
        const items = parseList({ items: reply }, 'items', parseAppPassword);
        if (!items) throw new Error('Unable to read app passwords. Reload to try again.');
        state.items = items;
      } catch (error) {
        if (current()) state.status = failureMessage(error);
      }
    },
    hideAppPassword() {
      this.appPasswords.secret = '';
    },
    async changeAppPassword(action, id) {
      const state = this.appPasswords, navigation = this.navigation;
      const current = () => state === this.appPasswords && navigation === this.navigation;
      if (state.busy || !this.showSecurity) return;
      const body = action === 'create' ? { name: this.appPasswordName.trim() }
        : action === 'revoke' ? { id } : state.undo;
      if (!body) return;
      state.busy = true; state.status = ''; state.secret = '';
      try {
        const reply = await this.api(action === 'create' ? APP_PASSWORDS : APP_PASSWORDS + '/' + action, body);
        if (!current()) return;
        if (action === 'create') {
          if (!isObject(reply) || typeof reply.secret !== 'string' || !/^[0-9a-f]{64}$/.test(reply.secret)) {
            throw new Error('Refresh the list and revoke the new credential before trying again.');
          }
          state.secret = reply.secret; this.appPasswordName = '';
        } else if (action === 'revoke') {
          if (!isObject(reply) || reply.id !== id || typeof reply.id !== 'string'
              || typeof reply.revision !== 'string' || !/^[1-9][0-9]{0,18}$/.test(reply.revision)) {
            throw new Error('Unable to offer Undo. Reload to check the credential.');
          }
          state.undo = { id: reply.id, revision: reply.revision };
          state.status = 'App password revoked.';
        } else {
          state.undo = null; state.status = 'App password restored.';
        }
        await this.loadAppPasswords();
      } catch (error) {
        if (current()) {
          state.status = action === 'create'
            ? failureMessage(error) + ' Refresh the list before issuing a replacement.'
            : failureMessage(error);
        }
      } finally {
        state.busy = false;
      }
    },
    async security() {
      const epoch = this.epoch, navigation = this.navigation;
      try {
        const [sessions, history] = await Promise.all([this.api('/sessions'), this.api('/auth/events')]);
        if (epoch !== this.epoch || navigation !== this.navigation) return;
        const devices = parseList(sessions, 'sessions', parseDeviceSession);
        const events = parseList(history, 'events', parseAuthEvent);
        if (!isCurrentAccountResponse(sessions, this.account) || !isCurrentAccountResponse(history, this.account)
            || devices === null || events === null) {
          throw new Error('Unable to read your sessions. Please retry.');
        }
        this.devices = devices; this.events = events;
      } catch (error) {
        if (epoch === this.epoch && navigation === this.navigation) this.status = failureMessage(error);
      }
    },
    async revoke(device) {
      if (device.current) { await this.signOut(); return; }
      const epoch = this.epoch, navigation = this.navigation;
      try {
        await this.api('/sessions/revoke', { id: device.id }, epoch);
        if (epoch === this.epoch && this.showSecurity) {
          const reload = this.showLocation();
          const reloadNavigation = this.navigation;
          await reload;
          if (epoch === this.epoch && reloadNavigation === this.navigation && !this.status) {
            this.status = 'Session revoked.';
          }
        }
      } catch (error) {
        if (epoch === this.epoch && navigation === this.navigation) this.status = failureMessage(error);
      }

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
          await this.showLocation();
        } else {
          this.account = identity;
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
      socket.onopen = () => { if (epoch === this.epoch) { this.retryDelay = INITIAL_RETRY_DELAY_MS; this.refresh(); } };
      socket.onmessage = (event: MessageEvent) => {
        const notice: unknown = event.data;
        if (epoch === this.epoch && notice === 'resync') this.refresh();
      };
      socket.onclose = () => {
        if (epoch !== this.epoch) return;
        this.socket = null;
        this.reconcileConnection(epoch);
      };
    }
  };
}
