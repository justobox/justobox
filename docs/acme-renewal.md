# Scheduled submission certificate renewal

Use operator-installed Certbot 5.10.0 with the webroot HTTP-01 challenge.
The HTTP server serves only the designated challenge webroot for validation.
The hostname must resolve publicly and port 80 must reach that webroot over
every published address. Submission can keep its existing bind address.
HTTP-01 requires no DNS API credentials. See the [license record](licenses.md).

Run Certbot and the installer as the submission service account. Give that
account a private Certbot config, work and log directory, and write access to
the designated challenge directory. Protect the webroot and its ancestors from untrusted writes. Keep Certbot state, the managed generation
directory and the trust bundle outside the webroot. Use a service-owned,
non-public environment file with the following variables exported:

- `PATH` with trusted directories containing the pinned Certbot and `justobox-server`.
- `JUSTOBOX_TLS_HOSTNAME`, `JUSTOBOX_TLS_GENERATIONS` and `JUSTOBOX_TLS_TRUST_FILE` as
  described in the [submission contract](submission.md#managed-certificates).
- `JUSTOBOX_CERTBOT_LINEAGE` set to the full expected path under the selected
  Certbot configuration directory, for example `/srv/justobox/acme/config/live/mail`.

The examples use an isolated Certbot state directory and a fixed certificate
name. Set `ACME_STATE`, `ACME_WEBROOT`, `ACME_EMAIL`, `ACME_DIRECTORY` and
`JUSTOBOX_HOOK` in the operator environment. Use an absolute, shell-safe executable
path for `JUSTOBOX_HOOK` pointing to the installed `scripts/certbot-deploy.sh`.
Set the ACME directory explicitly for each environment.

Issue the first certificate before starting submission:

```sh
certbot certonly --non-interactive --agree-tos --email "$ACME_EMAIL" \
  --config-dir "$ACME_STATE/config" --work-dir "$ACME_STATE/work" \
  --logs-dir "$ACME_STATE/log" --no-directory-hooks --server "$ACME_DIRECTORY" \
  --cert-name mail --webroot -w "$ACME_WEBROOT" -d "$JUSTOBOX_TLS_HOSTNAME" \
  --deploy-hook "$JUSTOBOX_HOOK"
```

Verify the installer succeeded before starting submission. Schedule the
following command twice daily with a supervised timer, loading the same
operator environment and routing failures and hook stderr to the operator.
Run only one scheduler per Certbot state directory.

```sh
certbot renew --non-interactive --cert-name mail --no-directory-hooks \
  --config-dir "$ACME_STATE/config" --work-dir "$ACME_STATE/work" \
  --logs-dir "$ACME_STATE/log" --server "$ACME_DIRECTORY" \
  --deploy-hook "$JUSTOBOX_HOOK"
```

Certbot can report a successful renewal when its deploy hook fails. Monitor
hook stderr and run `justobox-server certificate-status` independently. When
Certbot has a valid new pair and deployment failed, fix the reported cause and
rerun the installer without requesting another certificate:

```sh
RENEWED_LINEAGE="$JUSTOBOX_CERTBOT_LINEAGE" "$JUSTOBOX_HOOK"
justobox-server certificate-status
```

### Authorized staging drill

Use a disposable hostname, webroot and Certbot state, separate managed
generations, and a listener available only to the test client. Use the
[Let's Encrypt staging directory](https://letsencrypt.org/docs/staging-environment/)
and its designated staging trust roots in the disposable listener and client.
Verify initial issuance and a trusted submission handshake. Record the loaded
generation and expiry from `certificate-status`. Keep a client session open
and run the scheduled command once with `--force-renewal` in staging. Confirm
the generation changes, the open session continues, and a fresh session sees
the replacement.

Perform a second forced staging renewal with JUSTOBOX_TLS_TRUST_FILE pointed at
a nonexistent file for the Certbot process only. Keep the running listener's
environment intact. Check Certbot's hook failure output and confirm the old
generation still serves a fresh handshake. Restore the valid trust path
and replay the deploy hook with the correct lineage as shown above. Confirm
the newly issued generation is adopted and serves a trusted handshake.
Record sanitized evidence from both renewals. The local hook fixture tests process
arguments, environment and exit status. The staging drill exercises actual
issuance, challenge routing and trust-chain validation.
