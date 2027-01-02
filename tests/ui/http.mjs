// HTTP API acceptance for the deployed server, migrated from the Rust local
// HTTP suite. Node owns the wire-level response checks; Rust keeps unit and
// functional tests plus the Compose deployment fixtures. Each case spawns the
// real server binary with an unreachable database and a published web folder,
// then speaks raw TCP, mirroring the previous fixture exactly.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { copyFile, mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { createServer, connect } from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
const runnerDir = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(runnerDir, '..', '..');
const serverBinary = process.env.JUSTOBOX_TEST_SERVER
    ?? path.join(root, 'target', 'debug', 'justobox-server');
const WEB_ASSETS = [
    { url: '/', file: 'index.html', contentType: 'text/html; charset=utf-8' },
    { url: '/setup', file: 'setup.html', contentType: 'text/html; charset=utf-8' },
    { url: '/assets/setup.js', file: 'setup.js', contentType: 'text/javascript; charset=utf-8' },
    { url: '/assets/inbox.js', file: 'inbox.js', contentType: 'text/javascript; charset=utf-8' },
    { url: '/assets/inbox.css', file: 'inbox.css', contentType: 'text/css; charset=utf-8' },
    { url: '/assets/alpine.js', file: 'vendor/alpine.js', contentType: 'text/javascript; charset=utf-8' },
];
function freePort() {
    return new Promise((resolve, reject) => {
        const server = createServer();
        server.once('error', reject);
        server.listen(0, '127.0.0.1', () => {
            const address = server.address();
            if (address === null || typeof address === 'string') {
                reject(new Error('no ephemeral port'));
                return;
            }
            server.close(() => resolve(address.port));
        });
    });
}
/** The host environment minus any stray Justobox settings, so a developer
 * shell exporting unrelated values cannot flake the spawned server. */
function serviceEnvironment() {
    const environment = {};
    for (const [key, value] of Object.entries(process.env)) {
        if (!key.startsWith('JUSTOBOX_') && value !== undefined) {
            environment[key] = value;
        }
    }
    return environment;
}
/** Publishes the minimal web folder the server requires; compiled scripts are
 * placeholders their cases do not inspect, pages are the committed ones. */
async function publishWeb(directory) {
    const source = path.join(root, 'crates', 'server', 'web');
    await mkdir(path.join(directory, 'vendor'), { recursive: true });
    for (const page of ['index.html', 'setup.html']) {
        await copyFile(path.join(source, page), path.join(directory, page));
    }
    for (const [file, body] of [
        ['setup.js', 'fixture\n'],
        ['inbox.js', 'fixture\n'],
        ['inbox.css', 'fixture\n'],
        [path.join('vendor', 'alpine.js'), 'fixture\n'],
    ]) {
        await writeFile(path.join(directory, file), body);
    }
    await writeFile(path.join(directory, 'manifest.json'), `${JSON.stringify({ assets: WEB_ASSETS }, null, 2)}\n`);
}
class Service {
    port;
    child;
    directory;
    constructor(port, child, directory) {
        this.port = port;
        this.child = child;
        this.directory = directory;
    }
    static async given(origin = 'http://127.0.0.1:8080') {
        const port = await freePort();
        const directory = await mkdtemp(path.join(tmpdir(), 'justobox-http-'));
        let child;
        try {
            const secret = path.join(directory, 'db-password');
            await writeFile(secret, 'test-password-never-log');
            await publishWeb(path.join(directory, 'web'));
            child = spawn(serverBinary, [], {
                env: {
                    ...serviceEnvironment(),
                    JUSTOBOX_BIND: `127.0.0.1:${port}`,
                    JUSTOBOX_BROWSER_ORIGIN: origin,
                    JUSTOBOX_DB_HOST: '127.0.0.1',
                    JUSTOBOX_DB_PORT: '1',
                    JUSTOBOX_DB_PASSWORD_FILE: secret,
                    JUSTOBOX_WEB_DIR: path.join(directory, 'web'),
                },
                stdio: ['ignore', 'ignore', 'inherit'],
            });
            const service = new Service(port, child, directory);
            await service.waitUntilListening();
            return service;
        }
        catch (error) {
            child?.kill();
            await rm(directory, { recursive: true, force: true });
            throw error;
        }
    }
    async waitUntilListening() {
        const deadline = Date.now() + 5000;
        for (;;) {
            if (await this.probe()) {
                return;
            }
            assert.ok(Date.now() < deadline, 'service did not start');
            await delay(20);
        }
    }
    probe() {
        return new Promise(resolve => {
            const socket = connect(this.port, '127.0.0.1');
            const finish = (ok) => {
                socket.destroy();
                resolve(ok);
            };
            socket.once('connect', () => finish(true));
            socket.once('error', () => finish(false));
        });
    }
    async close() {
        this.child.kill();
        // A server that already exited (the regression a case may expose) never
        // emits another exit event; waiting for one would deadlock the runner.
        if (this.child.exitCode === null && this.child.signalCode === null) {
            await new Promise(resolve => {
                this.child.once('exit', () => resolve());
            });
        }
        await rm(this.directory, { recursive: true, force: true });
    }
    async raw(payload, split) {
        return new Promise((resolve, reject) => {
            const socket = connect(this.port, '127.0.0.1');
            socket.setTimeout(5000, () => {
                socket.destroy();
                reject(new Error('response deadline exceeded'));
            });
            let response = '';
            const write = () => {
                if (split === undefined) {
                    socket.write(payload);
                    return;
                }
                socket.write(payload.slice(0, split.afterBytes));
                setTimeout(() => socket.write(payload.slice(split.afterBytes)), split.delayMs);
            };
            socket.once('connect', write);
            socket.on('data', (chunk) => {
                response += chunk.toString('utf8');
            });
            socket.once('close', () => resolve(response));
            socket.once('error', error => {
                // Rejected requests can leave unread bytes, causing a reset on close.
                if (error.code === 'ECONNRESET') {
                    resolve(response);
                }
                else {
                    reject(error);
                }
            });
        });
    }
    async request(method, requestPath) {
        return this.raw(`${method} ${requestPath} HTTP/1.1\r\nHost: localhost\r\n\r\n`);
    }
}
function delay(ms) {
    return new Promise(resolve => setTimeout(resolve, ms));
}
function dnsGuidance(service, body) {
    const request = `POST /setup/dns HTTP/1.1\r\nOrigin: http://127.0.0.1:8080\r\nContent-Type: application/json\r\nContent-Length: ${body.length}\r\n\r\n${body}`;
    return service.raw(request);
}
/** An oversized input is rejected without the client necessarily reading the
 * response first: the server closes with unread request bytes, and the reset
 * can discard the already-sent rejection on some TCP stacks. Either outcome
 * must never be a success response. */
function rejectedOrReset(response) {
    return response === '' || response.startsWith('HTTP/1.1 400');
}
const bearer = 'a'.repeat(64);
const cases = [
    {
        name: 'when_reading_inbox_api_resources_without_credentials_the_request_is_denied',
        run: async (service) => {
            for (const path of ['/api/v1/mail/messages', '/api/v1/mail/messages?position=25', '/api/v1/mail/messages/1/body', '/api/v1/mail/messages/1/raw', '/mail-data/folders']) {
                assert.match(await service.request('GET', path), /^HTTP\/1\.1 401/, path);
            }
        },
    },
    {
        name: 'when_database_is_down_liveness_still_succeeds',
        run: async (service) => {
            assert.ok((await service.request('GET', '/live')).startsWith('HTTP/1.1 200'));
        },
    },
    {
        name: 'when_database_is_down_readiness_reports_unavailable_without_credentials',
        run: async (service) => {
            const response = await service.request('GET', '/ready');
            assert.ok(response.startsWith('HTTP/1.1 503'), response);
            assert.ok(response.endsWith('unavailable\n'));
            assert.ok(!response.includes('password'));
        },
    },
    {
        name: 'when_route_or_method_is_unsupported_the_request_is_rejected',
        run: async (service) => {
            assert.ok((await service.request('GET', '/unknown')).startsWith('HTTP/1.1 404'));
            assert.ok((await service.request('POST', '/ready')).startsWith('HTTP/1.1 405'));
        },
    },
    {
        name: 'when_request_line_is_malformed_or_oversized_it_is_rejected',
        run: async (service) => {
            const oversized = `GET /${'x'.repeat(1100)} HTTP/1.1\r\n\r\n`;
            assert.ok((await service.raw('GET /live HTTP/1.1 extra\r\n\r\n')).startsWith('HTTP/1.1 400'));
            assert.ok(rejectedOrReset(await service.raw(oversized)), 'oversized request line was not rejected');
        },
    },
    {
        name: 'when_request_arrives_in_fragments_it_is_accepted',
        run: async (service) => {
            const response = await service.raw('GET /live HTTP/1.1\r\n\r\n', {
                afterBytes: 'GET /li'.length,
                delayMs: 40,
            });
            assert.ok(response.startsWith('HTTP/1.1 200'), response);
        },
    },
    {
        name: 'when_headers_exceed_the_budget_the_request_is_rejected',
        run: async (service) => {
            const request = `GET /live HTTP/1.1\r\nX-Large: ${'x'.repeat(9000)}\r\n\r\n`;
            assert.ok(rejectedOrReset(await service.raw(request)), 'oversized headers were not rejected');
        },
    },
    {
        name: 'when_client_stops_sending_the_request_times_out',
        run: async (service) => {
            assert.ok((await service.raw('G')).startsWith('HTTP/1.1 400'));
            assert.ok((await service.request('GET', '/live')).startsWith('HTTP/1.1 200'));
        },
    },
    {
        name: 'when_account_credentials_are_missing_or_malformed_access_is_denied',
        run: async (service) => {
            // Uppercase A is not a lower-hex credential character, unlike the
            // valid-shape token of the fails-closed case below.
            for (const header of [
                '',
                'Authorization: Basic abc\r\n',
                'Authorization: Bearer short\r\n',
                `Authorization: Bearer ${'A'.repeat(64)}\r\n`,
                `Authorization: Bearer ${'a'.repeat(64)} extra\r\n`,
            ]) {
                const request = `GET /account HTTP/1.1\r\n${header}\r\n`;
                const response = await service.raw(request);
                assert.ok(response.startsWith('HTTP/1.1 401'), `${header}: ${response}`);
                assert.ok(response.includes('WWW-Authenticate: Bearer\r\n'));
                assert.ok(response.includes('Cache-Control: no-store\r\n'));
            }
        },
    },
    {
        name: 'when_validly_shaped_credentials_cannot_be_verified_access_fails_closed',
        run: async (service) => {
            const response = await service.raw(`GET /account HTTP/1.1\r\nAuthorization: Bearer ${bearer}\r\n\r\n`);
            assert.ok(response.startsWith('HTTP/1.1 503'), response);
            assert.ok(response.endsWith('unavailable\n'));
        },
    },
    {
        name: 'when_header_and_bearer_scheme_use_mixed_case_the_credential_is_still_verified',
        run: async (service) => {
            const request = `GET /account HTTP/1.1\r\naUtHoRiZaTiOn: bEaReR ${bearer}\r\n\r\n`;
            assert.ok((await service.raw(request)).startsWith('HTTP/1.1 503'));
        },
    },
    {
        name: 'when_authorization_or_request_framing_is_ambiguous_the_request_is_rejected',
        run: async (service) => {
            for (const headers of [
                'Authorization: Bearer a\r\nauthorization: Bearer b\r\n',
                ' Authorization: Bearer a\r\n',
                'Authorization : Bearer a\r\n',
                'Authorization: Bearer a\0\r\n',
                'Transfer-Encoding: chunked\r\n',
                'Content-Length: 1\r\n',
            ]) {
                const request = `GET /account HTTP/1.1\r\n${headers}\r\n`;
                assert.ok((await service.raw(request)).startsWith('HTTP/1.1 400'), headers);
            }
        },
    },
    {
        name: 'when_live_updates_have_no_session_no_upgrade_is_granted',
        run: async (service) => {
            assert.ok((await service.request('GET', '/events')).startsWith('HTTP/1.1 401'));
        },
    },
    {
        name: 'when_opening_the_inbox_a_password_form_and_local_scripts_are_served',
        run: async (service) => {
            const response = await service.request('GET', '/');
            assert.ok(response.startsWith('HTTP/1.1 200'), response);
            assert.ok(response.includes('autocomplete="current-password"'));
            assert.doesNotMatch(response, /1,024 bytes/);
            assert.ok(response.includes('/assets/inbox.js'));
            const accountNav = response.match(/<nav aria-label="Account">[\s\S]*?<\/nav>/)?.[0] ?? '';
            assert.ok(accountNav);
            assert.ok(!accountNav.includes('Refresh'), 'Refresh belongs in Inbox');
            assert.ok(!response.includes('x-text="connection"'), 'Connection status should not shift the mail pane');
            assert.match(response, /<nav[^>]*aria-label="Mail folders"[^>]*x-show="!showSecurity"/);
            assert.match(response, /<nav[^>]*aria-label="Mail folders"[^>]*>[\s\S]*?aria-label="Refresh mail"[\s\S]*?<\/nav>/);
            assert.doesNotMatch(response, /Refresh (?:Sent|Archive)/);
            assert.match(response, /<button[^>]*aria-label="Refresh mail"[^>]*x-bind:aria-busy=/);
            for (const field of ['cc', 'bcc']) {
                assert.ok(response.includes(`aria-controls="compose-${field}"`), `Missing optional ${field} control`);
            }
            assert.ok(response.includes("frame-ancestors 'none'"));
            assert.ok(!response.includes("'unsafe-eval'"));
            for (const asset of ['/assets/inbox.js', '/assets/inbox.css', '/assets/alpine.js']) {
                assert.ok((await service.request('GET', asset)).startsWith('HTTP/1.1 200'), asset);
            }
        },
    },
    {
        name: 'when_login_origin_is_missing_or_foreign_the_request_is_denied',
        run: async (service) => {
            // The origin is checked before the body is read, so the body is left
            // unsent; delivering it would only race the rejection's connection close.
            for (const origin of ['', 'Origin: null\r\n', 'Origin: http://foreign.test\r\n']) {
                const request = `POST /session HTTP/1.1\r\n${origin}Content-Type: application/json\r\nContent-Length: 2\r\n\r\n`;
                const response = await service.raw(request);
                assert.ok(response.startsWith('HTTP/1.1 403'), origin);
                assert.ok(response.includes('Open http://127.0.0.1:8080/ to use this inbox.'));
            }
        },
    },
    {
        name: 'when_session_cookie_is_malformed_or_ambiguous_the_request_is_rejected',
        run: async (service) => {
            for (const cookie of [`justobox_session=short`, `justobox_session=${bearer}; justobox_session=${bearer}`]) {
                const request = `GET /account HTTP/1.1\r\nCookie: ${cookie}\r\n\r\n`;
                assert.ok((await service.raw(request)).startsWith('HTTP/1.1 400'), cookie);
            }
        },
    },
    {
        name: 'when_a_send_exceeds_the_recipient_limit_the_response_explains_how_to_fix_it',
        async run(service) {
            const body = JSON.stringify({
                tenantId: '1', accountId: '1', recipients: [],
                bcc: Array.from({ length: 41 }, (_, index) => `a${index}@example.test`),
                subject: 'Recipient limit', message: '',
            });
            const response = await service.raw(`POST /compose HTTP/1.1\r\nOrigin: http://127.0.0.1:8080\r\nCookie: justobox_session=${'a'.repeat(64)}\r\nIdempotency-Key: ${'b'.repeat(32)}\r\nContent-Type: application/json\r\nContent-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`);
            assert.ok(response.startsWith('HTTP/1.1 422'));
            assert.ok(response.includes('Use at most 40 addresses per message.'));
        },
    },
    {
        name: 'when_password_login_input_is_malformed_or_over_budget_it_is_rejected_before_verification',
        run: async (service) => {
            const base = 'POST /session HTTP/1.1\r\nOrigin: http://127.0.0.1:8080\r\nContent-Type: application/json\r\n';
            for (const body of ['{}', '[]', '{', '{"username":"one","password":""}', '{"username":"one","password":"pw","scope":"other"}']) {
                const request = `${base}Idempotency-Key: ${'a'.repeat(32)}\r\nContent-Length: ${body.length}\r\n\r\n${body}`;
                assert.ok((await service.raw(request)).startsWith('HTTP/1.1 400'), body);
            }
            const oversized = 'POST /session HTTP/1.1\r\nOrigin: http://127.0.0.1:8080\r\nContent-Type: application/json\r\nContent-Length: 4097\r\n\r\n';
            assert.ok((await service.raw(oversized)).startsWith('HTTP/1.1 413'));
        },
    },
    {
        name: 'when_sign_in_uses_localhost_the_server_checks_the_attempt_key',
        run: async (service) => {
            const body = '{"username":"one","password":"test"}';
            for (const key of ['', 'Idempotency-Key: malformed\r\n']) {
                const request = `POST /session HTTP/1.1\r\nOrigin: http://localhost:8080\r\n${key}Content-Type: application/json\r\nContent-Length: ${body.length}\r\n\r\n${body}`;
                const response = await service.raw(request);
                assert.ok(response.startsWith('HTTP/1.1 400'));
                assert.ok(response.includes('A valid Idempotency-Key is required.'));
            }
        },
    },
    {
        name: 'when_bearer_and_browser_credentials_are_combined_the_scope_is_not_guessed',
        run: async (service) => {
            const request = `GET /account HTTP/1.1\r\nAuthorization: Bearer ${bearer}\r\nCookie: justobox_session=${bearer}\r\n\r\n`;
            assert.ok((await service.raw(request)).startsWith('HTTP/1.1 400'));
        },
    },
    {
        name: 'when_opening_a_bookmarked_mail_message_the_mail_page_loads',
        run: async (service) => {
            for (const path of ['/sign-in', '/mail', '/mail/inbox', '/mail/sent', '/mail/archive', '/mail/spam', '/mail/folder-42', '/mail/message/42']) {
                const response = await service.request('GET', path);
                assert.ok(response.startsWith('HTTP/1.1 200'), response);
                assert.ok(response.includes('/assets/inbox.js'));
            }
            assert.ok((await service.request('GET', '/mail/message/0042')).startsWith('HTTP/1.1 404'));
        },
    },
    {
        name: 'when_opening_first_run_setup_the_form_has_one_password_and_a_visibility_toggle',
        run: async (service) => {
            const response = await service.request('GET', '/setup');
            assert.ok(response.startsWith('HTTP/1.1 200'), response);
            const administrator = response.split('id="account-setup"')[1]?.split('</section>')[0] ?? '';
            assert.equal((administrator.match(/type="password"/g) ?? []).length, 1);
            assert.ok(response.includes('Show password'));
            assert.doesNotMatch(response, /1,024 bytes/);
            assert.ok(response.includes('Referrer-Policy: no-referrer'));
        },
    },
    {
        name: 'when_an_unauthenticated_visitor_requests_an_invite_the_server_requires_sign_in',
        run: async (service) => {
            const body = JSON.stringify({ email: 'new@example.test' });
            const request = `POST /admin/invites HTTP/1.1\r\nOrigin: http://127.0.0.1:8080\r\nContent-Type: application/json\r\nContent-Length: ${body.length}\r\n\r\n${body}`;
            assert.ok((await service.raw(request)).startsWith('HTTP/1.1 401'));
        },
    },
    {
        name: 'when_setup_origin_is_foreign_registration_is_denied',
        run: async (service) => {
            // The origin check precedes body reading; the body stays unsent.
            const request = 'POST /setup HTTP/1.1\r\nOrigin: http://foreign.test\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n';
            assert.ok((await service.raw(request)).startsWith('HTTP/1.1 403'));
        },
    },
    {
        name: 'when_setup_uses_a_remote_plain_http_origin_registration_is_denied',
        run: async (service) => {
            const request = 'POST /setup HTTP/1.1\r\nOrigin: http://mail.example.test\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n';
            assert.ok((await service.raw(request)).startsWith('HTTP/1.1 403'));
        },
        origin: 'http://mail.example.test',
    },
    {
        name: 'when_setup_has_unknown_or_duplicate_fields_it_is_rejected_before_database_access',
        run: async (service) => {
            const fields = `"token":"${'a'.repeat(64)}","email":"first@example.test","password":"a long enough password"`;
            for (const extra of ['"admin":true', '"email":"second@example.test"']) {
                const body = `{${fields},${extra}}`;
                const request = `POST /setup HTTP/1.1\r\nOrigin: http://127.0.0.1:8080\r\nContent-Type: application/json\r\nContent-Length: ${body.length}\r\n\r\n${body}`;
                assert.ok((await service.raw(request)).startsWith('HTTP/1.1 400'), extra);
            }
        },
    },
    {
        name: 'when_setup_is_a_positional_array_registration_is_rejected',
        run: async (service) => {
            const body = `["${'a'.repeat(64)}","first@example.test","a long enough password"]`;
            const request = `POST /setup HTTP/1.1\r\nOrigin: http://127.0.0.1:8080\r\nContent-Type: application/json\r\nContent-Length: ${body.length}\r\n\r\n${body}`;
            assert.ok((await service.raw(request)).startsWith('HTTP/1.1 400'));
        },
    },
    {
        name: 'when_opening_first_run_setup_dns_guidance_waits_for_a_mail_domain',
        run: async (service) => {
            const page = await service.request('GET', '/setup');
            for (const marker of [
                'src="/assets/alpine.js"',
                'x-data="setup"',
                'x-on:submit.prevent="loadDns"',
                'x-text="records.mailHost"',
                'id="dns-setup" hidden',
                'name="domain"',
            ]) {
                assert.ok(page.includes(marker), marker);
            }
            for (const record of ['IPv4 (A)', 'IPv6 (AAAA)', 'MX', 'SPF', 'DKIM', 'DMARC', 'PTR']) {
                assert.ok(page.includes(record), record);
            }
        },
    },
    {
        name: 'when_a_mail_domain_is_entered_dns_guidance_uses_its_record_names',
        run: async (service) => {
            const response = await dnsGuidance(service, '{"domain":" News.Example.Test. "}');
            assert.ok(response.startsWith('HTTP/1.1 200'), response);
            const body = response.split('\r\n\r\n')[1] ?? '';
            assert.deepEqual(JSON.parse(body), {
                domain: 'news.example.test',
                mailHost: 'mail.news.example.test',
                dkimOwner: '<selector>._domainkey.news.example.test',
                dmarcOwner: '_dmarc.news.example.test',
            });
        },
    },
    {
        name: 'when_mail_domain_input_is_invalid_the_guide_rejects_it',
        run: async (service) => {
            for (const body of [
                '{"domain":"https://example.test"}',
                '{"domain":"admin@example.test"}',
                '{"domain":"192.0.2.1"}',
                '{"domain":"localhost"}',
                '{"domain":"example..test"}',
                '{"domain":"example.test","domain":"another.test"}',
                '["example.test"]',
            ]) {
                assert.ok((await dnsGuidance(service, body)).startsWith('HTTP/1.1 400'), body);
            }
            // The origin is checked before the body is read, so it stays unsent.
            const foreign = 'POST /setup/dns HTTP/1.1\r\nOrigin: http://foreign.test\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n';
            assert.ok((await service.raw(foreign)).startsWith('HTTP/1.1 403'));
        },
    },
];
const failures = [];
for (const testCase of cases) {
    const service = await Service.given(testCase.origin);
    try {
        await testCase.run(service);
        console.log(`ok - ${testCase.name}`);
    }
    catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        failures.push(`${testCase.name}: ${message}`);
        console.error(`FAIL - ${testCase.name}: ${message}`);
    }
    finally {
        await service.close();
    }
}
if (failures.length > 0) {
    console.error(`http acceptance: ${failures.length} of ${cases.length} cases failed`);
    process.exit(1);
}
console.log(`http acceptance: all ${cases.length} cases passed`);
