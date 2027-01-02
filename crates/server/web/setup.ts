'use strict';

interface SetupAccount {
  username: string;
  outcome: 'created' | 'password_reset';
}

function parseSetupAccount(value: unknown): SetupAccount | null {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return null;
  const { username, outcome } = value as Record<string, unknown>;
  return typeof username === 'string' && username.length > 0
    && (outcome === 'created' || outcome === 'password_reset') ? { username, outcome } : null;
}

interface DnsRecords {
  domain: string;
  mailHost: string;
  dkimOwner: string;
  dmarcOwner: string;
}

function parseDnsRecords(value: unknown): DnsRecords | null {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return null;
  const { domain, mailHost, dkimOwner, dmarcOwner } = value as Record<string, unknown>;
  return typeof domain === 'string' && typeof mailHost === 'string'
    && typeof dkimOwner === 'string' && typeof dmarcOwner === 'string'
    ? { domain, mailHost, dkimOwner, dmarcOwner } : null;
}

const dnsUnavailable = 'DNS guidance is temporarily unavailable. Try again.';

function focusSetupElement(id: string): void {
  void Alpine.nextTick(() => document.getElementById(id)?.focus());
}

interface ManagedAccount {
  email: string;
  active: boolean;
  administrator: boolean;
}

function isManagedAccount(value: unknown): value is ManagedAccount {
  if (typeof value !== 'object' || value === null) return false;
  const account = value as Partial<ManagedAccount>;
  return typeof account.email === 'string' && typeof account.active === 'boolean'
    && typeof account.administrator === 'boolean';
}

async function invitePost(path: string, data: object): Promise<Response> {
  return fetch(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(data)
  });
}

function setupState() {
  let token = location.hash.slice(1);
  const showDns = token === 'dns';
  const showUsers = token === 'users';
  const showInvite = token.startsWith('invite=');
  let inviteToken = showInvite ? token.slice('invite='.length) : '';
  const accountReady = /^[0-9a-f]{64}$/.test(token);
  if (!showDns && !showUsers) history.replaceState(null, '', '/setup');
  if (!accountReady) token = '';

  return {
    showUsers,
    showInvite,
    managedAccounts: [] as ManagedAccount[],
    adminAllowed: false,
    inviteEmail: '',
    inviteUrl: '',
    invitedEmail: '',
    inviteStatus: '',
    inviteBusy: false,
    inviteCreated: false,
    accountReady,
    accountBusy: false,
    accountStatus: accountReady || showDns ? '' : 'Open the first-time setup link from the server logs.',
    passwordVisible: false,
    showDns,
    domain: '',
    dnsBusy: false,
    dnsStatus: '',
    records: null as DnsRecords | null,

    init() {
      if (this.showDns) focusSetupElement('mail-domain');
      if (this.showUsers) void this.loadAccounts();
      if (this.showInvite) void this.loadInvite();
    },

    async loadAccounts() {
      try {
        const response = await fetch('/admin/accounts');
        if (!response.ok) {
          this.inviteStatus = response.status === 401 || response.status === 403
            ? 'Sign in as the administrator to manage accounts.' : 'Unable to load accounts. Reload to try again.';
          return;
        }
        const data: unknown = await response.json();
        if (!Array.isArray(data) || !data.every(isManagedAccount)) throw new Error('Invalid accounts');
        this.managedAccounts = data;
        this.adminAllowed = true;
      } catch {
        this.inviteStatus = 'Unable to load accounts. Reload to try again.';
      }
    },

    async issueInvite() {
      if (this.inviteBusy) return;
      this.inviteBusy = true;
      this.inviteUrl = '';
      this.inviteStatus = '';
      try {
        const response = await invitePost('/admin/invites', { email: this.inviteEmail });
        if (!response.ok) {
          this.inviteStatus = (await response.text()).trim();
          return;
        }
        const data: unknown = await response.json();
        if (typeof data !== 'object' || data === null || !('inviteUrl' in data) || typeof data.inviteUrl !== 'string')
          throw new Error('Invalid invite');
        this.inviteUrl = data.inviteUrl;
        this.inviteStatus = 'Invite created. Copy the link and share it privately. It expires in 24 hours.';
        focusSetupElement('invite-link');
      } catch {
        this.inviteStatus = 'Unable to create the invite. Try again.';
      } finally {
        this.inviteBusy = false;
      }
    },

    async copyInvite() {
      try {
        await navigator.clipboard.writeText(this.inviteUrl);
        this.inviteStatus = 'Invite link copied.';
      } catch {
        const input = document.getElementById('invite-link');
        if (input instanceof HTMLInputElement) { input.focus(); input.select(); }
        this.inviteStatus = 'Copy the selected link.';
      }
    },

    async loadInvite() {
      try {
        const response = await invitePost('/invite/preview', { token: inviteToken });
        if (!response.ok) {
          this.inviteStatus = (await response.text()).trim();
          return;
        }
        const data: unknown = await response.json();
        if (typeof data !== 'object' || data === null || !('email' in data) || typeof data.email !== 'string')
          throw new Error('Invalid invite');
        this.invitedEmail = data.email;
        focusSetupElement('invite-password');
      } catch {
        this.inviteStatus = 'Unable to open the invite. Open the link again to retry.';
      }
    },

    async redeemInvite(event: SubmitEvent) {
      const form = event.currentTarget;
      if (!(form instanceof HTMLFormElement) || this.inviteBusy) return;
      const password = new FormData(form).get('password');
      if (typeof password !== 'string') return;
      this.inviteBusy = true;
      try {
        const response = await invitePost('/invite/redeem', { token: inviteToken, password });
        if (!response.ok) {
          this.inviteStatus = (await response.text()).trim();
          return;
        }
        form.reset();
        inviteToken = '';
        this.inviteCreated = true;
        this.inviteStatus = 'Account created. If you are already signed in, sign out or use a private window to sign in with this address.';
        focusSetupElement('invite-sign-in');
      } catch {
        this.inviteStatus = 'Unable to create the account. Try again.';
      } finally {
        this.inviteBusy = false;
      }
    },

    togglePassword() {
      this.passwordVisible = !this.passwordVisible;
    },

    clearDns() {
      this.records = null;
      this.dnsStatus = '';
    },

    async loadDns() {
      if (this.dnsBusy) return;
      this.dnsBusy = true;
      this.records = null;
      this.dnsStatus = 'Preparing DNS records…';
      try {
        const response = await fetch('/setup/dns', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ domain: this.domain })
        });
        if (response.ok) {
          this.records = parseDnsRecords(await response.json().catch(() => null));
          this.dnsStatus = this.records === null ? dnsUnavailable : '';
          if (this.records !== null) focusSetupElement('records-heading');
        } else if (response.status === 400) {
          this.dnsStatus = 'Enter a domain name such as example.org (up to 240 characters).';
          focusSetupElement('mail-domain');
        } else {
          this.dnsStatus = dnsUnavailable;
        }
      } catch {
        this.dnsStatus = 'The server could not be reached. Try again.';
      } finally {
        this.dnsBusy = false;
      }
    },

    async submitAccount(event: SubmitEvent) {
      const form = event.currentTarget;
      if (!(form instanceof HTMLFormElement) || this.accountBusy || !this.accountReady) return;
      const fields = new FormData(form);
      const email = fields.get('email');
      const password = fields.get('password');
      if (typeof email !== 'string' || typeof password !== 'string') return;
      const length = new TextEncoder().encode(password).length;
      if (length < 12 || length > 1024) {
        this.accountStatus = 'Choose a password between 12 and 1,024 bytes.';
        focusSetupElement('password');
        return;
      }

      this.accountBusy = true;
      this.accountStatus = 'Creating your account…';
      try {
        const response = await fetch('/setup', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ token, email, password })
        });
        if (response.ok || response.status === 403) {
          token = '';
          form.reset();
          this.passwordVisible = false;
          this.accountReady = false;
        }
        if (response.ok) {
          const account = parseSetupAccount(await response.json().catch(() => null));
          if (account?.outcome === 'created') {
            this.domain = account.username.split('@')[1] ?? '';
            this.dnsStatus = 'Administrator account created.';
            this.showDns = true;
            history.replaceState(null, '', '/setup#dns');
            focusSetupElement('mail-domain');
          } else {
            this.accountStatus = account?.outcome === 'password_reset'
              ? 'Administrator password updated. Back to sign in to continue.'
              : 'Setup request completed. Back to sign in to continue.';
          }
        } else if (response.status === 403) {
          this.accountStatus = (await response.text()).trim();
        } else if (response.status === 400) {
          this.accountStatus = 'Check your email and password and try again.';
        } else {
          this.accountStatus = 'The server could not complete setup. Try again.';
        }
      } catch {
        this.accountStatus = 'The server could not be reached. Try again.';
      } finally {
        this.accountBusy = false;
      }
    }
  };
}

document.addEventListener('alpine:init', () => {
  Alpine.data('setup', setupState);
});
