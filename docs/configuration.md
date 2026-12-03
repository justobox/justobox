# Justobox configuration

The server loads the settings for the command being run. Set environment variables before starting the process. For secret-file settings, supply a readable path and keep the file private. Commands report failure without printing supplied values or secret contents.

## Server binary

| Setting | Commands | Default or requirement |
| --- | --- | --- |
| `JUSTOBOX_DB_HOST` | HTTP, `smtp`, `submission`, `migrate`, `check`, `smtp-check`, `outbound*` | `db` |
| `JUSTOBOX_DB_PORT` | Same as database host | `5432` |
| `JUSTOBOX_DB_PASSWORD_FILE` | Same as database host | Required, 1–1024 bytes. Use the migrator password for `migrate` and the runtime password for other commands. |
| `JUSTOBOX_HTTPS` | HTTP | `0` for plain HTTP, `1` for TLS. With TLS, use an HTTPS browser origin and the certificate settings below. |
| `JUSTOBOX_BIND` | HTTP (no subcommand) | `0.0.0.0:8080` |
| `JUSTOBOX_BROWSER_ORIGIN` | HTTP | `http://127.0.0.1:8080`. Set the browser's HTTP(S) origin, including a non-default port when applicable. Loopback origins also accept localhost and loopback IP aliases on the same scheme and port. HTTPS enables Secure cookies. |
| `JUSTOBOX_SMTP_BIND` | `smtp` | `0.0.0.0:2525`. The Compose `smtp-check` probe checks container loopback on port 2525. |
| `JUSTOBOX_SUBMISSION_BIND` | `submission` | `127.0.0.1:2465` |
| `JUSTOBOX_TLS_CERT_FILE`, `JUSTOBOX_TLS_KEY_FILE` | Manual HTTPS or `submission`, `certificate-install` | Both required. PEM certificate chain and unencrypted private key. |
| `JUSTOBOX_TLS_GENERATIONS` | HTTPS, `submission`, `certificate-install`, `certificate-status` | Optional for `submission` and required for the two operator commands. Setting it selects a private managed certificate directory. |
| `JUSTOBOX_TLS_HOSTNAME`, `JUSTOBOX_TLS_TRUST_FILE` | Managed HTTPS or `submission`, `certificate-install` | Both required. Expected certificate hostname and PEM trust bundle. |
| `JUSTOBOX_OUTBOUND_SENDER` | `outbound`, `outbound-once`, `outbound-cancel`, `dkim-record`, `dkim-check` | Required. Exact authorized sender address. |
| `JUSTOBOX_OUTBOUND_TOKEN_FILE` | `outbound`, `outbound-once`, `outbound-cancel` | Required. Account token file with 64 ASCII bytes and no trailing newline. Dispatch rereads the file before each attempt. |
| `JUSTOBOX_RELAY_ADDRESS`, `JUSTOBOX_RELAY_NAME`, `JUSTOBOX_RELAY_CA_FILE` | `outbound`, `outbound-once` | Required. Relay host and implicit TLS port, expected certificate hostname, and PEM trust bundle. |
| `JUSTOBOX_RELAY_USERNAME`, `JUSTOBOX_RELAY_PASSWORD_FILE` | `outbound`, `outbound-once` | Set both for relay AUTH PLAIN over TLS. Both may be omitted for direct binary use with an IP-authorized relay. |
| `JUSTOBOX_DKIM_SELECTOR`, `JUSTOBOX_DKIM_KEY_FILE` | `outbound`, `outbound-once`, `dkim-record`, `dkim-check` | Both required for DNS commands. Set both to sign relay mail using an unencrypted RSA PKCS8 PEM key. |
| `JUSTOBOX_DNS_SERVER` | `dkim-check` | Required. Trusted DNS resolver IP and nonzero port. |

`password-hash` reads its input from standard input and needs no environment settings. `outbound-cancel` takes a queue ID as its command argument. See [submission](submission.md), [relay](outbound.md), and [DKIM](dkim.md) for file limits, credential formats, and operator procedures.

The migrator initializes `justobox.outbound_policy` with a 10-second Undo window and 30-day Sent retention. Later migration runs preserve the stored policy. The browser, outbound worker, and database write checks use those same values. Changing a value applies to existing rows based on their creation time.

## Docker Compose and provisioning

The root `compose.yaml` starts PostgreSQL, migrations, HTTP and local SMTP by default. Add the `submission`, `outbound` or `outbound-dkim` profile to enable the corresponding service. Choose one relay profile for a sender. To change modes, stop and remove the previous relay service before starting the other one. If you are switching to unsigned relay, unset both DKIM settings first.

| Host setting | Default or requirement |
| --- | --- |
| `JUSTOBOX_SECRET_DIR` | `./.secrets`. Contains the `bootstrap`, `migrator`, and `runtime` PostgreSQL password files. `scripts/start.py --secret-directory PATH` overrides it. |
| `JUSTOBOX_HTTP_PORT`, `JUSTOBOX_SMTP_PORT`, `JUSTOBOX_SUBMISSION_PORT` | Published loopback ports `8080`, `2525`, and `2465`. |
| `JUSTOBOX_BROWSER_ORIGIN` | Passed to the HTTP server. Set the exact browser origin when changing the published HTTP port. |
| `JUSTOBOX_TLS_CERT_FILE`, `JUSTOBOX_TLS_KEY_FILE` | Required host files when creating the `submission` service. Compose mounts them as read-only secrets. |
| `JUSTOBOX_OUTBOUND_SENDER`, `JUSTOBOX_RELAY_ADDRESS`, `JUSTOBOX_RELAY_NAME`, `JUSTOBOX_RELAY_USERNAME` | Required for either relay profile. Passed to the worker. |
| `JUSTOBOX_OUTBOUND_TOKEN_FILE`, `JUSTOBOX_RELAY_CA_FILE`, `JUSTOBOX_RELAY_PASSWORD_FILE` | Required host files for either relay profile. Compose mounts them as read-only secrets. |
| `JUSTOBOX_DKIM_SELECTOR`, `JUSTOBOX_DKIM_KEY_FILE` | Required for `outbound-dkim`. Compose mounts the key as a read-only secret. |
| `JUSTOBOX_TEST_INIT_SCRIPT`, `JUSTOBOX_TEST_PYTHON` | Rust deployment fixture settings. The fixture sets the disposable database init script for `compose.test.yaml`. Set the Python executable only when discovery fails. |

[Ansible provisioning](../ansible/README.md) uses inventory and group variables to generate systemd environment files. Database provisioning passes the migrator and runtime passwords to PostgreSQL bootstrap SQL through `JUSTOBOX_MIGRATOR_PASSWORD` and `JUSTOBOX_RUNTIME_PASSWORD` during setup. The [Certbot hook](acme-renewal.md) checks `RENEWED_LINEAGE` against the operator setting `JUSTOBOX_CERTBOT_LINEAGE` and passes the renewed PEM paths to `certificate-install`.
