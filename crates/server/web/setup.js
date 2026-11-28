'use strict';
function parseSetupAccount(value) {
    if (typeof value !== 'object' || value === null || Array.isArray(value))
        return null;
    const { username, outcome } = value;
    return typeof username === 'string' && username.length > 0
        && (outcome === 'created' || outcome === 'password_reset') ? { username, outcome } : null;
}
function parseDnsRecords(value) {
    if (typeof value !== 'object' || value === null || Array.isArray(value))
        return null;
    const { domain, mailHost, dkimOwner, dmarcOwner } = value;
    return typeof domain === 'string' && typeof mailHost === 'string'
        && typeof dkimOwner === 'string' && typeof dmarcOwner === 'string'
        ? { domain, mailHost, dkimOwner, dmarcOwner } : null;
}
const dnsUnavailable = 'DNS guidance is temporarily unavailable. Try again.';
function focusSetupElement(id) {
    void Alpine.nextTick(() => document.getElementById(id)?.focus());
}
function setupState() {
    let token = location.hash.slice(1);
    const showDns = token === 'dns';
    const accountReady = /^[0-9a-f]{64}$/.test(token);
    if (!showDns)
        history.replaceState(null, '', '/setup');
    if (!accountReady)
        token = '';
    return {
        accountReady,
        accountBusy: false,
        accountStatus: accountReady || showDns ? '' : 'Open the first-time setup link from the server logs.',
        passwordVisible: false,
        showDns,
        domain: '',
        dnsBusy: false,
        dnsStatus: '',
        records: null,
        init() {
            if (this.showDns)
                focusSetupElement('mail-domain');
        },
        togglePassword() {
            this.passwordVisible = !this.passwordVisible;
        },
        clearDns() {
            this.records = null;
            this.dnsStatus = '';
        },
        async loadDns() {
            if (this.dnsBusy)
                return;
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
                    if (this.records !== null)
                        focusSetupElement('records-heading');
                }
                else if (response.status === 400) {
                    this.dnsStatus = 'Enter a domain name such as example.org (up to 240 characters).';
                    focusSetupElement('mail-domain');
                }
                else {
                    this.dnsStatus = dnsUnavailable;
                }
            }
            catch {
                this.dnsStatus = 'The server could not be reached. Try again.';
            }
            finally {
                this.dnsBusy = false;
            }
        },
        async submitAccount(event) {
            const form = event.currentTarget;
            if (!(form instanceof HTMLFormElement) || this.accountBusy || !this.accountReady)
                return;
            const fields = new FormData(form);
            const email = fields.get('email');
            const password = fields.get('password');
            if (typeof email !== 'string' || typeof password !== 'string')
                return;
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
                    }
                    else {
                        this.accountStatus = account?.outcome === 'password_reset'
                            ? 'Administrator password updated. Back to sign in to continue.'
                            : 'Setup request completed. Back to sign in to continue.';
                    }
                }
                else if (response.status === 403) {
                    this.accountStatus = 'This setup link is invalid, expired, or already used. If setup is incomplete, ask the server operator for a fresh link.';
                }
                else if (response.status === 400) {
                    this.accountStatus = 'Check your email and password and try again.';
                }
                else {
                    this.accountStatus = 'The server could not complete setup. Try again.';
                }
            }
            catch {
                this.accountStatus = 'The server could not be reached. Try again.';
            }
            finally {
                this.accountBusy = false;
            }
        }
    };
}
document.addEventListener('alpine:init', () => {
    Alpine.data('setup', setupState);
});
