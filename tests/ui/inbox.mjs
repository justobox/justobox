// Playwright is explicitly requested for UI checks; Rust owns provisioning and SMTP.
import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { createInterface } from 'node:readline';
import { chromium } from 'playwright';
const input = createInterface({ input: process.stdin });
const lines = input[Symbol.asyncIterator]();
const config = JSON.parse((await lines.next()).value ?? '');
const browser = await chromium.launch({ headless: true });
const deadline = setTimeout(() => { console.error('UI acceptance exceeded three minutes'); process.exit(1); }, 180000);
const errors = [], external = [];
const context = await browser.newContext({ acceptDownloads: true });
const page = await context.newPage();
page.on('pageerror', error => errors.push(error.message));
page.on('request', request => { if (!request.url().startsWith(config.url))
    external.push(request.url()); });
page.on('dialog', () => { throw new Error('Product confirmation dialogs are forbidden'); });
async function signIn(target, username, password = config.password) {
    await target.getByLabel('Username', { exact: true }).fill(username);
    await target.getByLabel('Password', { exact: true }).fill(password);
    await target.getByRole('button', { name: 'Sign in', exact: true }).click();
}
async function rejectsBadPassword() {
    await page.goto(config.url);
    await page.getByLabel('Username', { exact: true }).focus();
    await page.keyboard.press('Tab');
    assert.equal(await page.getByLabel('Password', { exact: true }).evaluate(input => input === document.activeElement), true);
    await signIn(page, 'one@example.test', randomBytes(16).toString('hex'));
    await page.getByRole('status').filter({ hasText: 'Check your username and password' }).waitFor();
    assert.equal(await page.getByLabel('Password', { exact: true }).inputValue(), '');
}
async function togglesPasswordWithKeyboard() {
    const password = page.getByLabel('Password', { exact: true });
    const toggle = page.getByRole('button', { name: 'Show password' });
    await toggle.waitFor({ timeout: 2000 });
    await password.focus();
    await page.keyboard.press('Tab');
    assert.equal(await toggle.evaluate(button => button === document.activeElement), true);
    await page.keyboard.press('Space');
    assert.equal(await toggle.getAttribute('aria-pressed'), 'true');
    assert.equal(await password.getAttribute('type'), 'text');
    await page.keyboard.press('Space');
    assert.equal(await password.getAttribute('type'), 'password');
}
async function passwordVisibilityAndByteLimit() {
    await page.goto(config.url);
    await togglesPasswordWithKeyboard();
    await signIn(page, 'one@example.test', 'é'.repeat(513));
    await page.getByRole('status').filter({ hasText: '1,024 bytes' }).waitFor();
    await signIn(page, 'one@example.test', 'é'.repeat(512));
    await page.getByRole('status').filter({ hasText: 'Check your username and password' }).waitFor();
}
async function setupPasswordVisibilityAndByteLimit() {
    await page.goto(new URL('/setup#' + 'a'.repeat(64), config.url).href);
    await togglesPasswordWithKeyboard();
    await page.getByLabel('Email', { exact: true }).fill('setup@example.test');
    const password = page.getByLabel('Password', { exact: true });
    const submit = page.getByRole('button', { name: 'Create account' });
    await password.fill('é'.repeat(513));
    await submit.click();
    await page.getByRole('status').filter({ hasText: 'Choose a password between 12 and 1,024 bytes.' }).waitFor();
    await password.fill('é'.repeat(512));
    const request = page.waitForRequest(candidate => candidate.method() === 'POST' && new URL(candidate.url()).pathname === '/setup');
    await submit.click();
    await request;
}
async function signInRetryKeepsKeyUntilAResponseIsDefinitive() {
    const keys = [];
    const guidance = 'Open http://127.0.0.1:8080/ to use this inbox.';
    await page.route('**/session', async (route) => {
        keys.push(route.request().headers()['idempotency-key']);
        if (keys.length === 1)
            await route.fulfill({ status: 503 });
        else if (keys.length === 2)
            await route.fulfill({ status: 401 });
        else
            await route.fulfill({ status: 403, body: guidance });
    });
    await signIn(page, 'one@example.test');
    await page.getByRole('status').filter({ hasText: 'Service unavailable. Please retry.' }).waitFor();
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Check your username and password' }).waitFor();
    await signIn(page, 'one@example.test');
    await page.getByRole('status').filter({ hasText: guidance }).waitFor();
    assert.match(keys[0] ?? '', /^[0-9a-f]{32}$/);
    assert.equal(keys[0], keys[1]);
    assert.match(keys[2] ?? '', /^[0-9a-f]{32}$/);
    assert.notEqual(keys[1], keys[2]);
    await page.unroute('**/session');
}
async function readsAndDownloads() {
    await signIn(page, 'one@example.test');
    await page.getByRole('navigation', { name: 'Account' }).getByText('one@example.test', { exact: true }).waitFor();
    await page.getByRole('heading', { name: 'Inbox', exact: true }).waitFor();
    const cookie = (await context.cookies()).find(cookie => cookie.name === 'justobox_session');
    assert(cookie !== undefined && cookie.httpOnly && cookie.sameSite === 'Strict');
    assert(cookie !== undefined && cookie.expires > Date.now() / 1000 + 100 * 86400);
    await page.reload();
    await page.locator('.message').first().click();
    await page.getByRole('heading', { name: 'browser safety', exact: true }).waitFor();
    await page.locator('pre').filter({ hasText: 'Hello inbox <img' }).waitFor();
    assert.equal(await page.locator('article img, article [x-data]').count(), 0);
    assert.equal(await page.evaluate(() => window.mailExecuted), undefined);
    const downloadEvent = page.waitForEvent('download');
    await page.getByRole('link', { name: 'report.bin' }).click();
    const stream = await (await downloadEvent).createReadStream();
    if (stream === null)
        throw new Error('attachment download stream unavailable');
    const parts = [];
    for await (const part of stream)
        parts.push(part);
    assert.deepEqual(Buffer.concat(parts), Buffer.from([0, 255, 128, 65, 66, 67]));
}
async function keepsTheOpenMessageDuringRefresh() {
    const inbox = page.getByRole('region', { name: 'Inbox messages' });
    const body = page.getByRole('article', { name: 'Message' }).locator('pre');
    const selected = await body.textContent();
    assert.ok(selected?.includes('Hello inbox'));
    const messages = await inbox.locator('.message').allTextContents();
    const refresh = page.getByRole('button', { name: 'Refresh mail', exact: true });
    await waitForMailboxSocket();
    await refresh.and(page.locator('[aria-busy="false"]')).waitFor();
    const held = await holdNextInboxResponse();
    try {
        await refresh.click();
        await held.arrived;
        assert.equal(await refresh.getAttribute('aria-busy'), 'true');
        assert.notEqual(await refresh.locator('svg').evaluate(icon => getComputedStyle(icon).animationName), 'none');
        await page.emulateMedia({ reducedMotion: 'reduce' });
        assert.equal(await refresh.locator('svg').evaluate(icon => getComputedStyle(icon).animationName), 'none');
        assert.equal(await refresh.getAttribute('aria-busy'), 'true');
        assert.equal(await inbox.isVisible(), true);
        assert.equal(await body.isVisible(), true);
        assert.deepEqual(await inbox.locator('.message').allTextContents(), messages);
        assert.equal(await body.textContent(), selected);
    }
    finally {
        await page.emulateMedia({ reducedMotion: 'no-preference' });
        held.release();
        await page.unrouteAll({ behavior: 'wait' });
    }
    await refresh.and(page.locator('[aria-busy="false"]')).waitFor();
    assert.equal(await refresh.locator('svg').evaluate(icon => getComputedStyle(icon).animationName), 'none');
}
async function rejectsMalformedServerData() {
    await page.route('**/api/v1/mail/messages', async (route) => {
        await route.fulfill({ status: 200, contentType: 'application/json',
            body: JSON.stringify({ messages: { unexpected: true }, hasMore: false }) });
    });
    await page.getByRole('button', { name: 'Refresh mail', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Unable to read inbox. Please retry.' }).waitFor();
    await page.unroute('**/api/v1/mail/messages');
    await page.getByRole('button', { name: 'Refresh mail', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Unable to read inbox. Please retry.' }).waitFor({ state: 'hidden' });
    await page.locator('.message').first().waitFor();
    await page.route('**/api/v1/mail/messages/*/body', async (route) => {
        await route.fulfill({ status: 200, contentType: 'application/json',
            body: JSON.stringify({ text: 123, attachments: 'not-a-list' }) });
    });
    await page.locator('.message').first().click();
    await page.getByRole('status').filter({ hasText: 'Unable to read this message. Please retry.' }).waitFor();
    assert.equal(await page.locator('article pre').textContent(), '');
    await page.unroute('**/api/v1/mail/messages/*/body');
    await page.route('**/sessions', async (route) => {
        await route.fulfill({ status: 200, contentType: 'application/json',
            body: JSON.stringify({ sessions: 'not-a-list' }) });
    });
    await page.getByRole('link', { name: 'Devices and sign-ins', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Unable to read your sessions. Please retry.' }).waitFor();
    await page.unroute('**/sessions');
    await page.getByRole('link', { name: 'Devices and sign-ins', exact: true }).click();
    await page.locator('[aria-label="Devices and sign-ins"]').waitFor();
    await page.route('**/account', async (route) => {
        await route.fulfill({ status: 200, contentType: 'application/json', body: '{"tenantId":7}' });
    });
    await page.reload();
    await page.getByRole('heading', { name: 'Sign in', exact: true }).waitFor();
    await page.unroute('**/account');
    await page.reload();
    await page.waitForURL('**/mail/security');
    await page.getByRole('link', { name: 'Back to mail', exact: true }).click();
    await page.getByRole('heading', { name: 'Inbox', exact: true }).waitFor();
    await page.locator('.message').first().waitFor();
}
async function ignoresDeviceDataForAnotherAccount() {
    const identity = await page.evaluate(async () => (await fetch('/account')).json());
    const foreign = { tenantId: identity.tenantId, accountId: identity.accountId === '1' ? '2' : '1' };
    await page.route('**/sessions', route => route.fulfill({ json: { ...foreign, sessions: [] } }));
    try {
        await page.getByRole('link', { name: 'Devices and sign-ins', exact: true }).click();
        await page.getByRole('status').filter({ hasText: 'Unable to read your sessions. Please retry.' }).waitFor();
        await page.getByRole('link', { name: 'Back to mail', exact: true }).click();
    }
    finally {
        await page.unroute('**/sessions');
    }
}
async function waitForMailboxSocket() {
    await page.waitForFunction(() => {
        const socket = window.Alpine.$data(document.querySelector('main')).socket;
        return socket instanceof WebSocket && socket.readyState === WebSocket.OPEN;
    });
}
async function deliverMail() {
    process.stdout.write('{"action":"deliver"}\n');
    const delivery = JSON.parse((await lines.next()).value ?? '');
    assert(delivery.delivered);
}
async function reconnectsAndReceivesMail() {
    await waitForMailboxSocket();
    assert.equal(await page.getByText('Live updates connected', { exact: true }).count(), 0);
    await context.setOffline(true);
    await deliverMail();
    await context.setOffline(false);
    await page.reload();
    await page.getByRole('heading', { name: 'Inbox', exact: true }).waitFor();
    await page.locator('.message').first().click();
    await page.locator('pre').filter({ hasText: 'Delivered during reconnect' }).waitFor();
    await waitForMailboxSocket();
    const messages = page.locator('.message');
    const count = await messages.count();
    await deliverMail();
    await messages.nth(count).waitFor();
}
async function preventsDuplicateSignOut() {
    let finish;
    const responseReady = new Promise(resolve => { finish = resolve; });
    let requests = 0;
    await page.route('**/session/logout', async (route) => {
        requests++;
        await responseReady;
        const response = await route.fetch();
        await route.fulfill({ response });
    });
    await page.getByRole('button', { name: 'Sign out', exact: true }).click();
    const retry = page.getByRole('button', { name: 'Retry sign-out', exact: true });
    await retry.waitFor();
    const retryEnabled = await retry.isEnabled();
    if (retryEnabled)
        await retry.click();
    await new Promise(resolve => setTimeout(resolve, 150));
    const count = requests;
    finish();
    await page.getByRole('status').filter({ hasText: 'Signed out.' }).waitFor();
    await page.unrouteAll({ behavior: 'wait' });
    assert.equal(count, 1, 'Sign-out issued concurrent requests');
    assert.equal(retryEnabled, false, 'Retry was enabled before the first sign-out completed');
    await signIn(page, 'one@example.test');
    await page.getByRole('heading', { name: 'Inbox', exact: true }).waitFor();
    assert.equal((await context.request.get(`${config.url}/account`)).status(), 200);
}
async function revokesOtherDevices() {
    const other = await browser.newContext({ userAgent: 'Justobox second Playwright device' });
    const second = await other.newPage();
    await second.goto(config.url);
    await signIn(second, 'one@example.test');
    await second.getByRole('heading', { name: 'Inbox', exact: true }).waitFor();
    await page.getByRole('link', { name: 'Devices and sign-ins', exact: true }).click();
    await page.waitForURL('**/mail/security');
    await page.reload();
    await page.getByRole('heading', { name: 'Devices and sign-ins', exact: true }).waitFor();
    assert.equal(await page.getByRole('heading', { name: 'Inbox', exact: true }).isVisible(), false);
    assert.equal(await page.getByRole('navigation', { name: 'Mail folders' }).isVisible(), false);
    await page.getByRole('link', { name: 'Back to mail', exact: true }).click();
    await page.waitForURL('**/mail/inbox');
    await page.goBack();
    await page.getByRole('heading', { name: 'Devices and sign-ins', exact: true }).waitFor();
    const device = page.getByRole('listitem').filter({ hasText: 'Justobox second Playwright device' }).filter({ has: page.getByRole('button', { name: 'Revoke session', exact: true }) });
    await managesMailAppPassword();
    await device.getByRole('button', { name: 'Revoke session', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Session revoked' }).waitFor();
    await second.reload();
    await second.getByRole('heading', { name: 'Sign in', exact: true }).waitFor();
    await other.close();
    await page.getByRole('link', { name: 'Back to mail', exact: true }).click();
    await page.getByRole('heading', { name: 'Inbox', exact: true }).waitFor();
}
async function managesMailAppPassword() {
    const section = page.getByRole('region', { name: 'Mail app passwords' });
    const secret = section.getByLabel('New app password');
    const name = section.getByText('Desktop mail', { exact: true });
    const held = await holdNextResponse('**/settings-data/app-passwords', 'GET');
    try {
        await page.reload();
        await held.arrived;
        await section.getByLabel('App name').fill('Desktop mail');
        const issued = page.waitForResponse(response => response.url().endsWith('/settings-data/app-passwords')
            && response.request().method() === 'POST');
        await section.getByRole('button', { name: 'Create app password' }).click();
        assert.equal((await issued).status(), 201);
        await secret.waitFor();
        assert.match(await secret.inputValue(), /^[0-9a-f]{64}$/);
        await name.waitFor();
    }
    catch (error) {
        console.error(JSON.stringify({ stage: 'app password creation', errors, status: await section.getByRole('status').textContent() }));
        throw error;
    }
    finally {
        held.release();
        await page.unrouteAll({ behavior: 'wait' });
    }
    await held.finished;
    assert.equal(await name.isVisible(), true);
    await page.reload();
    await name.waitFor();
    assert.equal(await secret.isVisible(), false);
    await section.getByRole('button', { name: 'Revoke Desktop mail' }).click();
    await section.getByRole('button', { name: 'Undo revocation' }).click();
    await name.waitFor();
    await section.getByRole('button', { name: 'Revoke Desktop mail' }).click();
    await name.waitFor({ state: 'hidden' });
    await page.keyboard.press('Control+z');
    await name.waitFor();
}
async function discardsLateMailAfterSignOut() {
    try {
        await page.locator('.message').first().waitFor({ timeout: 10000 });
    }
    catch (error) {
        console.error(JSON.stringify({ stage: 'late-response setup',
            identity: await (await context.request.get(`${config.url}/account`)).json(),
            status: await page.getByRole('status').textContent(),
            errors,
            state: await page.evaluate(() => {
                const state = window.Alpine.$data(document.querySelector('main'));
                return { account: state.account, messages: state.messages, epoch: state.epoch,
                    refreshing: state.refreshing, refreshAgain: state.refreshAgain };
            }) }));
        throw error;
    }
    let release;
    const ready = new Promise(resolve => { release = resolve; });
    let fetched;
    const pending = new Promise(resolve => { fetched = resolve; });
    await page.route('**/api/v1/mail/messages/*/body', async (route) => {
        const response = await route.fetch();
        fetched();
        await ready;
        await route.fulfill({ response });
    });
    await page.locator('.message').first().click();
    await pending;
    await page.getByRole('button', { name: 'Sign out', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Signed out.' }).waitFor();
    release();
    await page.unrouteAll({ behavior: 'wait' });
    await signIn(page, 'other@example.test');
    await page.getByRole('heading', { name: 'Inbox', exact: true }).waitFor();
    assert.equal(await page.locator('.message').count(), 0);
    assert.equal(await page.locator('pre').textContent(), '');
}
async function clearsPrivateStateWhenAnotherTabChangesAccount() {
    const sibling = await context.newPage();
    await sibling.goto(config.url);
    await sibling.getByRole('heading', { name: 'Inbox', exact: true }).waitFor();
    let signedIn;
    const changed = new Promise(resolve => { signedIn = resolve; });
    let identityRequested;
    const requested = new Promise(resolve => { identityRequested = resolve; });
    let releaseIdentity;
    const verified = new Promise(resolve => { releaseIdentity = resolve; });
    let identityDelivered;
    const delivered = new Promise(resolve => { identityDelivered = resolve; });
    let reconnected = false;
    const reconnecting = () => { reconnected = true; };
    page.on('websocket', reconnecting);
    // Delay the reconnect identity response until the new shared cookie is established.
    await page.route('**/account', async (route) => {
        identityRequested();
        await changed;
        await verified;
        const response = await context.request.get(`${config.url}/account`);
        await route.fulfill({ response });
        identityDelivered();
    });
    await sibling.getByRole('button', { name: 'Sign out', exact: true }).click();
    await sibling.getByRole('status').filter({ hasText: 'Signed out.' }).waitFor();
    await signIn(sibling, 'other@example.test');
    await sibling.getByRole('heading', { name: 'Inbox', exact: true }).waitFor();
    signedIn();
    let prematureReconnect;
    let oldInbox;
    try {
        await requested;
        await new Promise(resolve => setTimeout(resolve, 1600));
        prematureReconnect = reconnected;
        oldInbox = await holdNextInboxResponse();
    }
    finally {
        releaseIdentity();
        page.off('websocket', reconnecting);
        await delivered;
        await page.unroute('**/account');
    }
    assert.equal(prematureReconnect, false, 'Reconnect started before current identity was verified');
    await oldInbox.arrived;
    console.error('UI: previous inbox response is held');
    try {
        await page.waitForFunction(() => !document.querySelector('article pre')?.textContent);
        await sibling.close();
        if (await page.getByRole('button', { name: 'Sign out', exact: true }).count()) {
            await page.getByRole('button', { name: 'Sign out', exact: true }).click();
            await page.getByRole('status').filter({ hasText: 'Signed out.' }).waitFor();
        }
        await signIn(page, 'one@example.test');
        await page.getByRole('heading', { name: 'Inbox', exact: true }).waitFor();
        console.error('UI: first account signed in again');
        await page.locator('.message').first().waitFor({ timeout: 10000 });
    }
    finally {
        oldInbox.release();
        await oldInbox.finished;
        await page.unrouteAll({ behavior: 'wait' });
    }
}
async function mockComposerReady(attachments) {
    const identity = await page.evaluate(async () => (await fetch('/account')).json());
    await page.route('**/compose/readiness', route => route.fulfill({ json: {
            tenantId: identity.tenantId, accountId: identity.accountId, externalQueueEnabled: true, maxRecipients: 40, attachments,
        } }));
}
async function dropsFilesAndUndoesRemovalBeforeSending() {
    await mockComposerReady({ maxFileBytes: 1024, maxFiles: 10, maxStagedFiles: 20, uploadLifetimeSeconds: 3600 });
    const uploaded = new Map();
    const sends = [];
    await page.route('**/compose/attachments', route => {
        const body = route.request().postDataJSON();
        const id = route.request().headers()['idempotency-key'] ?? '';
        uploaded.set(body.filename, id);
        return route.fulfill({ json: { id, sizeBytes: Buffer.from(body.data, 'base64').length } });
    });
    await page.route('**/compose', route => {
        sends.push(route.request().postDataJSON());
        return route.fulfill({ json: { local: 1, queued: 0 } });
    });
    try {
        await page.getByRole('button', { name: 'Compose', exact: true }).click();
        const area = page.getByRole('group', { name: 'Message attachments' });
        await area.waitFor();
        await dropAttachmentFiles(area);
        await area.getByText('Attached', { exact: true }).last().waitFor();
        const first = area.getByRole('listitem').filter({ hasText: 'keep.txt' });
        const second = area.getByRole('listitem').filter({ hasText: 'discard.txt' });
        await first.getByRole('button', { name: 'Remove', exact: true }).click();
        await first.waitFor({ state: 'detached' });
        await page.keyboard.press('Control+z');
        await first.waitFor();
        await second.getByRole('button', { name: 'Remove', exact: true }).click();
        await page.getByRole('button', { name: 'Send', exact: true }).click();
        await area.waitFor({ state: 'detached' });
        assert.deepEqual(sends.map(send => [send.attachmentIds, send.discardAttachmentIds]), [[[uploaded.get('keep.txt')], [uploaded.get('discard.txt')]]]);
    }
    finally {
        for (const path of ['readiness', 'attachments', '']) {
            await page.unroute(path ? '**/compose/' + path : '**/compose');
        }
    }
}
async function dropAttachmentFiles(area) {
    const dataTransfer = await page.evaluateHandle(() => {
        const transfer = new DataTransfer();
        transfer.items.add(new File(['keep'], 'keep.txt'));
        transfer.items.add(new File(['discard'], 'discard.txt'));
        return transfer;
    });
    await area.dispatchEvent('drop', { dataTransfer });
    await dataTransfer.dispose();
}
async function reportsTheRecipientLimitAfterSend() {
    await mockComposerReady();
    try {
        await page.getByRole('button', { name: 'Compose', exact: true }).click();
        await page.getByText('This account can queue mail for external delivery.', { exact: false }).waitFor();
        assert.equal(await page.getByText(/at most 40 addresses/i).count(), 0);
        const cc = page.getByLabel('Cc', { exact: true });
        const bcc = page.getByLabel('Bcc', { exact: true });
        assert.equal(await cc.isVisible(), false);
        assert.equal(await bcc.isVisible(), false);
        await page.getByRole('button', { name: '+Cc', exact: true }).click();
        await page.waitForFunction(() => document.activeElement?.id === 'compose-cc');
        assert.equal(await bcc.isVisible(), false);
        await page.getByRole('button', { name: '+Bcc', exact: true }).click();
        await page.waitForFunction(() => document.activeElement?.id === 'compose-bcc');
        await bcc.fill(Array.from({ length: 41 }, (_, index) => `a${index}@example.test`).join(', '));
        await page.getByRole('button', { name: 'Send', exact: true }).click();
        await page.getByRole('status').filter({ hasText: 'Use at most 40 addresses per message.' }).waitFor();
        await page.getByRole('button', { name: 'Close', exact: true }).click();
    }
    finally {
        await page.unroute('**/compose/readiness');
    }
}
async function showsQueuedMailWhenTheWorkerHasNotPolledRecently() {
    const identity = await page.evaluate(async () => (await fetch('/account')).json());
    await page.route('**/compose/readiness', route => route.fulfill({ json: {
            tenantId: identity.tenantId, accountId: identity.accountId, externalQueueEnabled: true, maxRecipients: 40,
            queue: {
                pendingMessages: 2, maxPendingMessages: 100, pendingBytes: 512, maxPendingBytes: 1024,
                oldestPendingSeconds: 180, retryingRecipients: 1, workerRecentlyActive: false,
            },
        } }));
    try {
        await page.getByRole('button', { name: 'Compose', exact: true }).click();
        const status = page.getByRole('status').filter({ hasText: '2 of 100 messages, 50% of storage used.' });
        await status.filter({ hasText: 'Oldest queued: 3 min.' })
            .filter({ hasText: 'Recipients awaiting retry: 1.' })
            .filter({ hasText: 'No recent delivery worker activity.' }).waitFor();
        await page.getByRole('button', { name: 'Close', exact: true }).click();
    }
    finally {
        await page.unroute('**/compose/readiness');
    }
}
async function ignoresQueueStatusForAnAccountInAnotherTab() {
    const current = await page.evaluate(async () => (await fetch('/account')).json());
    const foreign = { tenantId: current.tenantId === '1' ? '2' : '1', accountId: current.accountId };
    await page.route('**/compose/readiness', route => route.fulfill({ json: {
            ...foreign, externalQueueEnabled: true, maxRecipients: 40,
            queue: {
                pendingMessages: 9, maxPendingMessages: 100, pendingBytes: 512, maxPendingBytes: 1024,
                oldestPendingSeconds: 180, retryingRecipients: 1, workerRecentlyActive: true,
            },
        } }));
    try {
        await page.getByRole('button', { name: 'Compose', exact: true }).click();
        await page.getByRole('status').filter({ hasText: 'Could not check external sending availability.' })
            .waitFor({ timeout: 5000 });
        assert.equal(await page.getByText('9 of 100 messages', { exact: false }).count(), 0);
        await page.getByRole('button', { name: 'Close', exact: true }).click();
    }
    finally {
        await page.unroute('**/compose/readiness');
    }
}
async function keepsTheDraftEditableWhenTheQueueIsFull() {
    await mockComposerReady();
    const full = 'The external mail queue is full. Check Sent and retry when queued mail has cleared.';
    await page.route('**/compose', route => route.fulfill({ status: 429, body: full }));
    try {
        await page.getByRole('button', { name: 'Compose', exact: true }).click();
        await page.getByText('This account can queue mail for external delivery.', { exact: false }).waitFor();
        await page.getByLabel('To', { exact: true }).fill('remote@example.net');
        const message = page.getByRole('textbox', { name: 'Message', exact: true });
        await message.fill('Keep this draft');
        const documentTop = () => message.evaluate(field => field.getBoundingClientRect().top + window.scrollY);
        const before = await documentTop();
        await page.getByRole('button', { name: 'Send', exact: true }).click();
        await page.getByRole('status').filter({ hasText: full }).waitFor({ timeout: 5000 });
        assert.equal(await documentTop(), before);
        assert.equal(await page.getByRole('group', { name: 'Send status' }).getAttribute('tabindex'), '0');
        assert.equal(await message.inputValue(), 'Keep this draft');
        assert.equal(await message.isEditable(), true);
        await page.getByRole('button', { name: 'Close', exact: true }).click();
    }
    finally {
        await page.unroute('**/compose');
        await page.unroute('**/compose/readiness');
    }
}
async function composesAndRetriesAfterLostReply() {
    const attempts = [];
    await page.route('**/compose', async (route) => {
        const request = route.request();
        attempts.push([request.headers()['idempotency-key'], request.postData()]);
        if (attempts.length > 1) {
            await route.continue();
            return;
        }
        const response = await route.fetch();
        assert.equal(response.status(), 200);
        await route.abort();
    });
    try {
        await page.getByRole('button', { name: 'Compose', exact: true }).click();
        await page.getByLabel('To', { exact: true }).fill('two@example.test');
        await page.getByLabel('Subject', { exact: true }).fill('Sent from the inbox');
        await page.getByRole('textbox', { name: 'Message', exact: true }).fill('Hello from the composer');
        await page.getByRole('button', { name: 'Send', exact: true }).click();
        await page.getByRole('button', { name: 'Retry send', exact: true }).click();
        await page.getByRole('status').filter({ hasText: 'Delivered locally.' }).waitFor();
        assert.equal(attempts.length, 2);
        assert.match(attempts[0]?.[0] ?? "", /^[0-9a-f]{32}$/);
        assert.deepEqual(attempts[0], attempts[1]);
    }
    finally {
        await page.unroute('**/compose');
    }
}
async function reportsTheActualUndoOutcome() {
    await page.route('**/compose', route => route.fulfill({ json: {
            local: 1, queued: 1, sendId: '123', undoUntil: '2026-01-01T00:00:10Z', undoRemainingMs: 10_000
        } }));
    await page.route('**/compose/undo/123', route => route.fulfill({ json: [
            { address: 'two@example.test', role: 'to', kind: 'local', status: 'delivered', attempts: 0 },
            { address: 'remote@example.net', role: 'bcc', kind: 'remote', status: 'cancelled', attempts: 0 }
        ] }));
    try {
        await page.getByRole('button', { name: 'Compose', exact: true }).click();
        await page.getByRole('textbox', { name: 'To', exact: true }).fill('two@example.test, remote@example.net');
        await page.getByRole('button', { name: 'Send', exact: true }).click();
        await page.getByRole('button', { name: 'Undo', exact: true }).click();
        await page.getByText('Stopped delivery to 1 recipient. 1 local delivery remains.', { exact: true }).waitFor();
    }
    finally {
        await page.unroute('**/compose');
        await page.unroute('**/compose/undo/123');
    }
}
async function readsTheSentCopy() {
    await page.getByRole('link', { name: 'Sent', exact: true }).click();
    const sent = page.getByRole('region', { name: 'Sent messages' });
    await sent.getByText('two@example.test', { exact: true }).waitFor();
    assert.equal(await sent.getByText('Delivered locally', { exact: true }).count(), 0);
    assert.equal(await sent.getByText('Relay acceptance means the relay took responsibility for delivery.', { exact: true }).count(), 0);
    await sent.getByRole('button', { name: 'Sent from the inbox' }).click();
    await sent.getByText('Hello from the composer', { exact: true }).waitFor();
}
async function preparesANewSendForSelectedFailedRecipients() {
    const { tenantId, accountId } = await (await context.request.get(config.url + '/account')).json();
    const scope = { tenantId, accountId };
    await page.route('**/sent', route => route.fulfill({ json: { ...scope, sends: [{
                    id: '456', sentAt: '2026-11-28T00:00:00Z', read: true, subject: 'Failed send', recipients: [
                        { address: 'first@example.net', role: 'cc', kind: 'remote', status: 'failed', attempts: 1 },
                        { address: 'second@example.net', role: 'bcc', kind: 'remote', status: 'failed', attempts: 1 },
                        { address: 'two@example.test', role: 'to', kind: 'local', status: 'delivered', attempts: 0 }
                    ]
                }] } }));
    await page.route('**/sent/message/456', route => route.fulfill({ json: { ...scope, text: 'Original body' } }));
    try {
        await page.getByRole('link', { name: 'Sent', exact: true }).click();
        const sent = page.getByRole('region', { name: 'Sent messages' });
        await sent.getByRole('button', { name: 'Failed send', exact: true }).waitFor();
        await sent.getByText('BCC', { exact: true }).waitFor();
        await sent.getByRole('checkbox', { name: 'second@example.net' }).check();
        await page.getByRole('button', { name: 'Resend to selected recipients' }).click();
        const compose = page.getByRole('region', { name: 'Compose' });
        await compose.waitFor();
        assert.equal(await compose.getByRole('textbox', { name: 'To', exact: true }).inputValue(), '');
        assert.equal(await compose.getByRole('textbox', { name: 'Bcc', exact: true }).inputValue(), 'second@example.net');
        assert.equal(await compose.getByRole('textbox', { name: 'Message' }).inputValue(), 'Original body');
        await compose.getByRole('button', { name: 'Close', exact: true }).click();
    }
    finally {
        await page.unroute('**/sent');
        await page.unroute('**/sent/message/456');
    }
}
async function ignoresSentDataForAnotherAccount() {
    const sent = page.getByRole('region', { name: 'Sent messages' });
    const detail = '**/sent/message/*';
    const list = '**/sent';
    const current = await (await context.request.get(config.url + '/account')).json();
    const foreign = { tenantId: current.tenantId === '1' ? '2' : '1', accountId: current.accountId };
    await page.route(detail, route => route.fulfill({ json: { ...foreign, text: 'Other account body' } }));
    try {
        const [response] = await Promise.all([
            page.waitForResponse(candidate => candidate.url().includes('/sent/message/')),
            sent.getByRole('button', { name: 'Sent from the inbox' }).click()
        ]);
        assert.equal((await response.json()).tenantId, foreign.tenantId);
        await sent.getByRole('status').filter({ hasText: /Unable to load this sent message/ }).waitFor();
        assert.equal(await sent.getByText('Other account body', { exact: true }).count(), 0);
    }
    finally {
        await page.unroute(detail);
    }
    await page.route(list, route => route.fulfill({ json: { ...foreign, sends: [{
                    id: '1', subject: 'Other account subject', sentAt: '2026-11-28T00:00:00Z', read: true, recipients: []
                }] } }));
    try {
        await page.getByRole('button', { name: 'Refresh mail', exact: true }).click();
        await sent.getByText('Unable to load Sent. Please retry.', { exact: true }).waitFor();
        assert.equal(await sent.getByText('Other account subject', { exact: true }).count(), 0);
    }
    finally {
        await page.unroute(list);
    }
}
async function roundTripThroughArchive(bookmark, restoreLabel, contents) {
    const archive = page.getByRole('region', { name: 'Archived messages' });
    await page.getByRole('button', { name: 'Move to Archive' }).click();
    await archive.waitFor();
    await page.getByRole('status').filter({ hasText: 'Moved to Archive.' }).waitFor();
    const id = new URL(bookmark).pathname.split('/').at(-1);
    await archive.getByRole('button', { name: id, exact: true }).waitFor();
    const refreshed = page.waitForResponse('**/mail-data/archive');
    await page.getByRole('button', { name: 'Refresh mail', exact: true }).click();
    assert.ok((await refreshed).ok());
    assert.equal(page.url(), bookmark);
    if (restoreLabel === 'Restore to Inbox')
        await archivedInboxCopyRemainsReadableInJmap(id);
    await page.reload();
    await page.getByRole('article', { name: 'Message' }).getByText(contents, { exact: false }).waitFor();
    await page.getByRole('button', { name: restoreLabel }).click();
    await page.getByRole('status').filter({ hasText: 'Restored to the original folder.' }).waitFor();
    assert.equal(page.url(), bookmark);
    await archive.waitFor({ state: 'hidden' });
}
async function archivedInboxCopyRemainsReadableInJmap(id) {
    const placement = await (await context.request.get(config.url + '/mail-data/message/' + id)).json();
    const response = await context.request.post(config.url + '/jmap', {
        headers: { Origin: new URL(config.url).origin },
        data: {
            using: ['urn:ietf:params:jmap:core', 'urn:ietf:params:jmap:mail'],
            methodCalls: [['Email/get', { accountId: placement.accountId, ids: [placement.localId] }, 'archived']],
        },
    });
    assert.equal(response.status(), 200);
    const reply = (await response.json()).methodResponses[0][1];
    assert.equal(reply.list[0]?.id, placement.localId);
    assert.deepEqual(reply.notFound, []);
}
async function archivedCopiesKeepTheirBookmarks() {
    const sent = page.getByRole('region', { name: 'Sent messages' });
    await page.getByRole('link', { name: 'Sent', exact: true }).click();
    await sent.getByRole('button', { name: 'Sent from the inbox' }).click();
    await sent.getByText('Hello from the composer', { exact: true }).waitFor();
    const sentBookmark = page.url();
    assert.match(sentBookmark, /\/mail\/message\/[1-9][0-9]*$/);
    await roundTripThroughArchive(sentBookmark, 'Restore to Sent', 'Hello from the composer');
    await page.getByRole('button', { name: 'Sign out', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Signed out.' }).waitFor();
    await signIn(page, 'one@example.test');
    await page.waitForURL('**/mail/inbox');
    const inbox = page.getByRole('region', { name: 'Inbox messages' });
    const article = page.getByRole('article', { name: 'Message' });
    await inbox.locator('.message').first().click();
    await page.getByRole('button', { name: 'Move to Archive' }).waitFor();
    const inboxBookmark = page.url();
    const text = (await article.locator('pre').textContent())?.trim() ?? '';
    assert.ok(text);
    assert.notEqual(inboxBookmark, sentBookmark);
    await roundTripThroughArchive(inboxBookmark, 'Restore to Inbox', text);
    await page.goBack();
    await page.waitForURL('**/mail/inbox');
    await page.goForward();
    await page.waitForURL(inboxBookmark);
    await article.getByText(text, { exact: false }).waitFor();
    await page.getByRole('button', { name: 'Sign out', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Signed out.' }).waitFor();
    await page.goto(inboxBookmark);
    await page.waitForURL('**/sign-in?next=*');
    await signIn(page, 'one@example.test');
    await page.waitForURL(inboxBookmark);
    await article.getByText(text, { exact: false }).waitFor();
}
async function inaccessibleBookmarksDoNotExposeOrMoveMail() {
    const bookmark = page.url();
    const id = new URL(bookmark).pathname.split('/').at(-1);
    const sibling = await browser.newContext();
    try {
        const other = await sibling.newPage();
        await other.goto(bookmark);
        await other.waitForURL('**/sign-in?next=*');
        await signIn(other, 'other@example.test');
        await other.getByRole('status').filter({ hasText: 'Message unavailable.' }).waitFor();
        assert.equal(other.url(), bookmark);
        const move = await sibling.request.post(new URL('/mail-data/move', bookmark).href, {
            headers: { Origin: new URL(bookmark).origin },
            data: { id, folder: 'archive' },
        });
        assert.equal(move.status(), 404);
        assert.equal((await sibling.request.get(config.url + `/api/v1/mail/messages/${id}/raw`)).status(), 404);
        const response = await sibling.request.post(config.url + '/mail-data/read', {
            headers: { Origin: new URL(bookmark).origin }, data: { id, read: true },
        });
        assert.equal(response.status(), 404);
    }
    finally {
        await sibling.close();
    }
}
async function managesFoldersAndUndoesBatchMoves() {
    await page.getByRole('link', { name: 'Inbox', exact: true }).click();
    await page.getByRole('textbox', { name: 'Folder name' }).fill('Projects');
    await page.getByRole('button', { name: 'Create folder' }).click();
    const projects = page.getByRole('link', { name: 'Projects', exact: true });
    await projects.waitFor();
    const inbox = page.getByRole('region', { name: 'Inbox messages' });
    const first = inbox.getByRole('checkbox').first();
    const target = inbox.locator('label.message-check').first();
    await target.click({ position: { x: 2, y: 2 } });
    assert.ok(await first.isChecked());
    await inbox.getByRole('checkbox').nth(1).check();
    await page.getByText('2 messages selected', { exact: true }).waitFor();
    await page.getByLabel('Move to folder').selectOption({ label: 'Projects' });
    await page.getByRole('button', { name: 'Move selected' }).click();
    await page.getByRole('status').filter({ hasText: 'Moved 2 messages.' }).waitFor();
    const held = await holdNextInboxResponse();
    await page.getByRole('button', { name: 'Refresh mail', exact: true }).click();
    await held.arrived;
    await projects.click();
    const listing = page.getByRole('region', { name: 'Projects messages' });
    await listing.locator('.message').nth(1).waitFor();
    await page.getByRole('button', { name: 'Delete folder' }).click();
    await page.getByRole('status').filter({ hasText: 'Move messages out before deleting this folder.' }).waitFor();
    await page.keyboard.press('Control+z');
    await page.getByRole('status').filter({ hasText: 'Move undone.' }).waitFor();
    await page.waitForURL('**/mail/inbox');
    held.release();
    await held.finished;
    await page.unroute('**/api/v1/mail/messages');
    await page.getByText('2 messages selected', { exact: true }).waitFor();
    await inbox.locator('input:checked').nth(1).waitFor();
    assert.equal(await inbox.locator('input:checked').count(), 2);
    await projects.click();
    await page.reload();
    await page.getByRole('heading', { name: 'Projects' }).waitFor();
    await page.getByRole('button', { name: 'Delete folder' }).click();
    await page.waitForURL('**/mail/inbox');
    await projects.waitFor({ state: 'hidden' });
    await page.getByRole('status').filter({ hasText: 'Folder deleted.' }).waitFor();
    await page.keyboard.press('Control+z');
    await projects.waitFor();
    await projects.click();
    await page.getByRole('button', { name: 'Delete folder' }).click();
    await page.getByRole('button', { name: 'Undo folder deletion' }).click();
    await projects.waitFor();
    await inbox.getByRole('checkbox').first().check();
    await page.getByRole('button', { name: 'Move to Trash' }).click();
    await page.getByRole('status').filter({ hasText: 'Moved 1 message.' }).waitFor();
    await page.getByRole('link', { name: 'Trash', exact: true }).click();
    const trash = page.getByRole('region', { name: 'Trash messages' });
    await trash.locator('.message').first().waitFor();
    await page.getByRole('button', { name: 'Undo move' }).click();
    await page.waitForURL('**/mail/inbox');
    await page.getByText('1 message selected', { exact: true }).waitFor();
}
async function oldFolderUndoCannotRestoreANewerDeletion() {
    const path = config.url + '/mail-data/folders';
    const headers = { Origin: new URL(config.url).origin };
    const list = await (await context.request.get(path)).json();
    const folder = list.folders.find((item) => item.name === 'Projects')?.folder;
    assert.ok(folder);
    const post = (action, deletion) => context.request.post(path, { headers, data: { action, folder, deletion } });
    const first = await (await post('delete')).json();
    assert.equal((await post('restore', first.deletion)).status(), 200);
    const second = await (await post('delete')).json();
    assert.equal((await post('restore', first.deletion)).status(), 409);
    assert.equal((await post('restore', second.deletion)).status(), 200);
}
async function delayedFolderListPreservesNewFolders() {
    const pattern = '**/mail-data/folders';
    const held = await holdNextResponse(pattern, 'GET');
    try {
        await page.getByRole('link', { name: 'Inbox', exact: true }).click();
        await held.arrived;
        await page.getByRole('textbox', { name: 'Folder name' }).fill('After refresh');
        await page.getByRole('button', { name: 'Create folder' }).click();
        const folder = page.getByRole('link', { name: 'After refresh' });
        await folder.waitFor();
        held.release();
        await held.finished;
        await folder.click();
        await page.getByRole('heading', { name: 'After refresh' }).waitFor();
        await page.getByRole('button', { name: 'Delete folder' }).click();
        await page.waitForURL('**/mail/inbox');
    }
    finally {
        held.release();
        await page.unroute(pattern);
    }
}
async function openingAnotherMessageMarksItReadWhileTheFirstUpdateWaits() {
    const pattern = '**/mail-data/read';
    const inbox = await (await context.request.get(config.url + '/api/v1/mail/messages')).json();
    const [first, second] = inbox.messages;
    const headers = { Origin: new URL(config.url).origin };
    for (const item of [first, second]) {
        const response = await context.request.post(config.url + '/mail-data/read', {
            headers, data: { id: item.id, read: false },
        });
        assert.equal(response.status(), 200);
    }
    const held = await holdNextResponse(pattern, 'POST');
    try {
        const listing = page.getByRole('region', { name: 'Inbox messages' });
        await listing.getByRole('button', { name: first.localId, exact: true }).click();
        await held.arrived;
        await listing.getByRole('button', { name: second.localId, exact: true }).click();
        await page.getByRole('button', { name: 'Mark unread' }).waitFor();
    }
    finally {
        held.release();
        await held.finished;
        await page.unroute(pattern);
    }
}
async function staleUndoLeavesTheWholeBatchInPlace() {
    const headers = { Origin: new URL(config.url).origin };
    const path = config.url + '/mail-data/moves';
    const inbox = await (await context.request.get(config.url + '/api/v1/mail/messages')).json();
    const [first, second] = inbox.messages;
    const items = [first, second];
    assert.ok(first && second);
    const moved = await context.request.post(path, {
        headers, data: { moves: items.map(item => ({ id: item.id, folder: 'archive', revision: item.revision })) },
    });
    assert.equal(moved.status(), 200);
    const { moved: placements } = await moved.json();
    const change = await context.request.post(path, { headers, data: { moves: [{ id: second.id, folder: 'spam' }] } });
    assert.equal(change.status(), 200);
    const undo = await context.request.post(path, { headers, data: {
            moves: placements.map(({ message }) => ({ id: message.id, revision: message.revision, folder: 'inbox' })),
        } });
    assert.equal(undo.status(), 409);
    const placement = await (await context.request.get(config.url + '/mail-data/message/' + first.id)).json();
    assert.equal(placement.folder, 'archive');
    const restore = await context.request.post(path, {
        headers, data: { moves: items.map(item => ({ id: item.id, folder: 'inbox' })) },
    });
    assert.equal(restore.status(), 200);
}
async function readsFlagsAndShowsRawMessage() {
    await page.getByRole('link', { name: 'Inbox', exact: true }).click();
    const inbox = page.getByRole('region', { name: 'Inbox messages' });
    await inbox.locator('.message').first().click();
    const bookmark = page.url();
    await page.getByRole('button', { name: 'Mark unread' }).click();
    await page.getByRole('button', { name: 'Mark read' }).waitFor();
    const placement = await (await context.request.get(bookmark.replace('/mail/', '/mail-data/'))).json();
    assert.equal(placement.read, false);
    await page.getByRole('button', { name: 'Show original' }).click();
    await page.getByLabel('Original message source').filter({ hasText: /Subject:/i }).waitFor();
    const link = await page.getByRole('link', { name: 'Download original' }).getAttribute('href');
    assert.ok(link);
    const original = await context.request.get(new URL(link, bookmark).href);
    assert.equal(original.status(), 200);
    assert.equal(original.headers()['content-type'], 'application/octet-stream');
    assert.match((await original.body()).toString('utf8'), /Subject:/i);
    await page.getByRole('button', { name: 'Mark spam' }).click();
    await page.getByRole('heading', { name: 'Spam' }).waitFor();
    await page.getByRole('button', { name: 'Not spam' }).click();
    await inbox.waitFor();
}
async function holdNextInboxResponse() {
    return holdNextResponse('**/api/v1/mail/messages', 'GET');
}
async function holdNextResponse(pattern, method) {
    let release;
    const ready = new Promise(resolve => { release = resolve; });
    let arrived;
    const received = new Promise(resolve => { arrived = resolve; });
    let finished;
    const completed = new Promise(resolve => { finished = resolve; });
    let held = false;
    await page.route(pattern, async (route) => {
        if (held || route.request().method() !== method) {
            await route.continue();
            return;
        }
        held = true;
        const response = await route.fetch();
        arrived();
        await ready;
        try {
            await route.fulfill({ response });
        }
        finally {
            finished();
        }
    });
    return { arrived: received, release, finished: completed };
}
try {
    const scenarios = [
        ['setup password visibility and byte limit', setupPasswordVisibilityAndByteLimit],
        ['password rejection', rejectsBadPassword], ['password visibility and byte limit', passwordVisibilityAndByteLimit],
        ['sign-in retry', signInRetryKeepsKeyUntilAResponseIsDefinitive], ['read and download', readsAndDownloads],
        ['delayed refresh', keepsTheOpenMessageDuringRefresh],
        ['malformed server data', rejectsMalformedServerData], ['serialized sign-out', preventsDuplicateSignOut],
        ['other account devices', ignoresDeviceDataForAnotherAccount], ['reconnect', reconnectsAndReceivesMail], ['device revocation', revokesOtherDevices],
        ['account switch', clearsPrivateStateWhenAnotherTabChangesAccount], ['late response', discardsLateMailAfterSignOut], ['recipient limit after send', reportsTheRecipientLimitAfterSend], ['queue readiness', showsQueuedMailWhenTheWorkerHasNotPolledRecently], ['other account queue status', ignoresQueueStatusForAnAccountInAnotherTab], ['queue full', keepsTheDraftEditableWhenTheQueueIsFull], ['compose retry', composesAndRetriesAfterLostReply],
        ['undo outcome', reportsTheActualUndoOutcome], ['attachment removal undo', dropsFilesAndUndoesRemovalBeforeSending], ['retry selected', preparesANewSendForSelectedFailedRecipients], ['sent copy', readsTheSentCopy], ['foreign sent response', ignoresSentDataForAnotherAccount],
        ['message bookmarks across moves', archivedCopiesKeepTheirBookmarks],
        ['inaccessible bookmark', inaccessibleBookmarksDoNotExposeOrMoveMail],
        ['folders and batch undo', managesFoldersAndUndoesBatchMoves],
        ['stale folder undo', oldFolderUndoCannotRestoreANewerDeletion],
        ['read status, raw source and spam', readsFlagsAndShowsRawMessage],
        ['stale undo leaves moves atomic', staleUndoLeavesTheWholeBatchInPlace],
        ['delayed folder list', delayedFolderListPreservesNewFolders],
        ['parallel read updates', openingAnotherMessageMarksItReadWhileTheFirstUpdateWaits],
    ];
    for (const [name, run] of scenarios) {
        console.error(`UI: ${name}`);
        await run();
    }
    assert.deepEqual(errors, []);
    assert.deepEqual(external, []);
    process.stdout.write('{"action":"passed"}\n');
}
finally {
    clearTimeout(deadline);
    input.close();
    await browser.close();
}
