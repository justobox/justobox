'use strict';

const form = document.querySelector('#setup');
const feedback = document.querySelector('#status');
const password = document.querySelector('#password');
const visibility = document.querySelector('#visibility');
const submit = form.querySelector('[type=submit]');
const token = location.hash.slice(1);
history.replaceState(null, '', '/setup');

if (/^[0-9a-f]{64}$/.test(token)) {
  form.hidden = false;
} else {
  feedback.textContent = 'Open the first-time setup link from the server logs.';
}

visibility.addEventListener('click', () => {
  const show = password.type === 'password';
  password.type = show ? 'text' : 'password';
  visibility.textContent = show ? 'Hide password' : 'Show password';
});

form.addEventListener('submit', async (event) => {
  event.preventDefault();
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
      body: JSON.stringify({ token, email: form.elements.email.value, password: password.value })
    });
    if (response.ok) {
      const { username } = await response.json();
      form.reset();
      form.hidden = true;
      feedback.textContent = 'Account created. Back to sign in to continue as ' + username + '.';
    } else if (response.status === 403) {
      form.reset();
      form.hidden = true;
      feedback.textContent = 'This setup link is invalid, expired, or already used. If setup is incomplete, ask the server operator for a fresh link.';
    } else if (response.status === 400) {
      feedback.textContent = 'Check your email and password and try again.';
    } else {
      feedback.textContent = 'The server could not complete setup. Try again.';
    }
  } catch {
    feedback.textContent = 'The server could not be reached. Try again.';
  } finally {
    submit.disabled = false;
  }
});
