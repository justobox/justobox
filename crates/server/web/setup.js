'use strict';
/** The setup response is untrusted; validate it before showing the username. */
function parseSetupAccount(value) {
    if (typeof value !== 'object' || value === null || Array.isArray(value))
        return null;
    const username = value['username'];
    return typeof username === 'string' && username.length > 0 ? { username } : null;
}
const form = document.querySelector('#setup');
const feedback = document.querySelector('#status');
const password = document.querySelector('#password');
const visibility = document.querySelector('#visibility');
if (!(form instanceof HTMLFormElement) || !(feedback instanceof HTMLElement)
    || !(password instanceof HTMLInputElement) || !(visibility instanceof HTMLButtonElement)) {
    throw new Error('Setup page markup is incomplete');
}
const submit = form.querySelector('[type=submit]');
if (!(submit instanceof HTMLButtonElement)) {
    throw new Error('Setup submit control is missing');
}
const token = location.hash.slice(1);
history.replaceState(null, '', '/setup');
if (/^[0-9a-f]{64}$/.test(token)) {
    form.hidden = false;
}
else {
    feedback.textContent = 'Open the first-time setup link from the server logs.';
}
visibility.addEventListener('click', () => {
    const show = password.type === 'password';
    password.type = show ? 'text' : 'password';
    visibility.textContent = show ? 'Hide password' : 'Show password';
});
form.addEventListener('submit', async (event) => {
    event.preventDefault();
    const email = form.elements.namedItem('email');
    if (!(email instanceof HTMLInputElement))
        return;
    const length = new TextEncoder().encode(password.value).length;
    if (length < 12 || length > 1024) {
        feedback.textContent = 'Choose a password between 12 and 1,024 bytes.';
        password.focus();
        return;
    }
    submit.disabled = true;
    feedback.textContent = 'Creating your account…';
    try {
        const response = await fetch('/setup', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ token, email: email.value, password: password.value })
        });
        if (response.ok) {
            const account = parseSetupAccount(await response.json());
            form.reset();
            form.hidden = true;
            feedback.textContent = account !== null
                ? 'Account created. Back to sign in to continue as ' + account.username + '.'
                : 'Account created. Back to sign in to continue.';
        }
        else if (response.status === 403) {
            form.reset();
            form.hidden = true;
            feedback.textContent = 'This setup link is invalid, expired, or already used. If setup is incomplete, ask the server operator for a fresh link.';
        }
        else if (response.status === 400) {
            feedback.textContent = 'Check your email and password and try again.';
        }
        else {
            feedback.textContent = 'The server could not complete setup. Try again.';
        }
    }
    catch {
        feedback.textContent = 'The server could not be reached. Try again.';
    }
    finally {
        submit.disabled = false;
    }
});
