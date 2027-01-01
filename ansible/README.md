# Debian and Ubuntu provisioning

This provisions a **dedicated** Debian 12/13 or Ubuntu 24.04/26.04 VM with systemd, Python 3, SSH and sudo already available. It prepares the current development server; it does not establish production readiness. Application clients default to private networks until Internet deployment acceptance is complete.

## Inputs and first run

Use a Linux controller (or a Linux VM/WSL environment) with Python 3.11+:

```sh
python3 -m venv .venv-ansible
.venv-ansible/bin/pip install -r ansible/requirements.txt
cp ansible/inventory.example.yml /private/path/inventory.yml
.venv-ansible/bin/ansible-vault create /private/path/secrets.yml
```

Fill in the example inventory. Put the database and object storage credentials for your selected mode in the Vault file. Passwords use independent 32â€“128 character alphanumeric, underscore or hyphen values. The RustFS access key uses 20â€“64 uppercase letters and digits. Retain backups and never check secrets into Git. Do not enable Ansible debug logging.

Supply a reviewed **raw Linux executable** for Justobox. With managed RustFS, supply its reviewed executable through an immutable HTTPS artifact URL (`justobox_rustfs_url`) or a controller-side file (`justobox_rustfs_source`). Extract upstream archives before supplying either source. Neither role runs a remote installer or builds on the server. Match CPU architecture and libc to the VM. Supply SHA-256 values and exact-release license/build review references; there is no unaudited default RustFS release. Preserve artifact notices when distributing.

### Object storage

- `justobox_storage_backend: rustfs` installs the managed RustFS role and configures the HTTP service to use its loopback endpoint. Supply the RustFS artifact settings and RustFS administrator credentials listed in the example inventory.
- `justobox_storage_backend: external` skips the RustFS role. Set `justobox_s3_endpoint` to the provider's HTTPS endpoint with a trusted certificate. An existing managed RustFS service and its data are preserved when switching inventory modes.

For either mode, set `justobox_s3_region` and `justobox_s3_bucket` to match the provider and put a bucket-scoped `justobox_s3_access_key` and `justobox_s3_secret_key` in Vault. Create the private bucket and grant that pair access to it. For managed RustFS, run the playbook first and use its administrator credentials on port 9000 on the server or through SSH forwarding. Then verify the configured credentials and bucket as the service account:

```sh
sudo systemd-run --wait --pipe --collect --uid=justobox \
  --property=EnvironmentFile=/etc/justobox/http.env \
  /usr/local/lib/justobox/justobox-server storage-check
```

PostgreSQL, Certbot and utilities follow distribution package policies. `justobox_certbot_package` may specify an exact APT version. PostgreSQL must be 15+ on port 5432 and listen only on loopback; its OS-managed policy is not rewritten. The web and mail hostnames must resolve to this VM and may use the same DNS name. On a shared hostname the ACME HTTP listener serves challenges from both service webroots, and each service retains its own certificate and renewal state. On a shared hostname either challenge writer can prove control of that DNS name to the certificate authority. Every published address must reach the Justobox challenge listener on port 80 for HTTP-01. Configure cloud firewalls separately. The Rust web listeners support IPv4 and IPv6 under the Linux default `net.ipv6.bindv6only=0`. The port-25 receiver also supports both families under that setting. Authenticated submission on port 465 binds IPv4. Publish a mail AAAA record only when the VM accepts IPv6 SMTP connections.

```sh
.venv-ansible/bin/ansible-playbook -i /private/path/inventory.yml ansible/site.yml \
  -e @/private/path/secrets.yml --ask-vault-pass --limit mail1 --forks 1
```

Use `--ask-become-pass` if sudo requires it. Keep SSH host-key checking enabled. Preflight runs before changes. `--check` is useful only after initial provisioning: dependent checks require installed packages, binaries and certificates. Test on a disposable VM before using real data.

### Create the first administrator

After the playbook succeeds, SSH into the provisioned VM from a private terminal. Replace `web.example.org` with the inventory's `justobox_web_hostname` and run:

```sh
sudo -u justobox-migrator env \
  JUSTOBOX_DB_HOST=127.0.0.1 \
  JUSTOBOX_DB_PASSWORD_FILE=/etc/justobox/migrator.password \
  JUSTOBOX_BROWSER_ORIGIN=https://web.example.org \
  /usr/local/lib/justobox/justobox-server setup-link
```

Open the printed HTTPS link in your browser, create the administrator, then sign in with the email shown on the setup page. Keep the link private. It expires after 30 minutes. If it expires before you finish, run the same command again to replace it.

Once you create the administrator, setup closes. Running provisioning again leaves registration closed. If you lose the administrator password, use the same command with `setup-link --reset` to request a [password reset link](../docs/browser-inbox.md#local-provisioning-and-recovery).

## Managed services

- Root-owned binaries/configuration and separate `justobox`, `justobox-migrator`, and `rustfs` accounts. Listeners have only the capability to bind low ports.
- Distribution PostgreSQL, restricted migration/runtime roles, and existing migrations. Existing passwords are **not** rotated by replacing Vault values: rotate database passwords and credential files together. Runtime services cannot read the migration password.
- When managed RustFS is selected, the API listens on `127.0.0.1:9000`, the console on `127.0.0.1:9001`, and data lives under `/var/lib/rustfs` without redundancy. Mount storage before provisioning and arrange independent backups. Use an SSH tunnel for console access.
- Justobox serves assets, API, and WebSockets directly over HTTPS on 443. Its separate HTTP-01 process serves challenges and redirects browser requests to HTTPS on port 80.
- `justobox-http`, `justobox-smtp` (25), and `justobox-submission` (implicit TLS on 465). No outbound worker is enabled; review the [relay contract](../docs/outbound.md) before enabling delivery. Port 25 is public over IPv6 and IPv4 on hosts with the Ubuntu default `net.ipv6.bindv6only=0` and uses the plaintext development receiver without STARTTLS. It accepts unauthenticated mail for known local recipients. Apply the documented [internet ingress safeguards](../docs/next-implementation-steps.md) before using it for production mail. IMAP/POP and submission on 587 are not implemented.

## Firewall

The `inet justobox` nftables table defaults to dropping inbound IPv4/IPv6 traffic. It accepts loopback, established/related flows, ICMP (including IPv6 discovery and path-MTU traffic), DHCP client responses, SSH from `justobox_admin_networks`, HTTP on 80 for ACME, public SMTP on 25, and ports 443/465 from `justobox_client_networks`. Other TCP/UDP ports stay closed, including 5432, 8080, 9000 and 9001. Outbound traffic is unrestricted; existing established sessions remain until they close.

Set your actual SSH port (`ansible_port` or `justobox_ssh_port`) and administration source ranges **before applying**. SSH ranges default to all addresses to reduce accidental lockout; narrow them in inventory. Keep an out-of-band console. Public application access requires `justobox_allow_public_access: true` and public client CIDRs. Port 80 stays public for ACME even with private application access.

The role atomically reloads its owned table on every run, repairing kernel drift, and persists it with `justobox-firewall.service`. It refuses other existing nftables tables. Reconcile UFW, firewalld, iptables, Docker networking and other managers before using this dedicated host. The distribution `nftables.service` loader is disabled without flushing rules. Forwarding and provider firewalls are outside this role. Console recovery: correct inventory and reapply, or temporarily remove only this table with `nft delete table inet justobox`.

## Certificates and updates

The Rust ACME HTTP listener first serves challenge webroots. Certbot obtains separate `web` and `mail` lineages before HTTPS and Justobox listeners start. Web state stays root-owned under `/var/lib/justobox-web-acme`; mail state and generations stay private to Justobox under `/var/lib/justobox`. Separate twice-daily timers use explicit hooks and isolated state. Both hooks reuse [`certificate-install`](../docs/submission.md#managed-certificates) with distinct managed stores. HTTP and submission hot-reload a validated certificate for new connections. Provisioning replays hooks to recover failed deployment without reissuing; this intentionally creates a fresh managed certificate generation on every provisioning run. Existing lineages are checked for hostname and expiry. A hostname change or expired certificate stops deployment; explicitly issue a matching replacement in the isolated state before retrying. Lineages are not silently reused for new names.

Perform the [staging drill](../docs/acme-renewal.md#authorized-staging-drill) with disposable DNS/state and matching staging trust roots before live issuance. `justobox_acme_directory` selects the endpoint; `justobox_tls_trust_file` must trust its issuer. Do not switch staging/live against an existing lineage in place.

Monitor journal output and failures from `justobox-acme-web`, `justobox-acme-mail`, `justobox-certificate-status`, and `justobox-web-certificate-status`. Certbot may return success after a failed deploy hook. The hourly status timers check the certificates actually loaded by HTTP and submission. Connect these results to operator alerting. Prune retired generations only after confirming a replacement is active, keeping protected known-good backups.

Update artifact/package pins and rerun to deploy approved versions. Rerun full provisioning to switch an existing host from the legacy proxy to direct HTTPS. The app-only updater preserves the previous listener configuration until full provisioning runs. Successful provisioning restarts RustFS and Justobox even when files are unchanged, so retries activate files left by an interrupted earlier run. Expect a brief service interruption; certificate renewal itself still uses hot reload. RustFS readiness is checked before continuing. Migrations run before Justobox listener startup/restart. This is not a zero-downtime database upgrade: schedule maintenance, stop existing listeners if schema compatibility requires it, and back up PostgreSQL/RustFS first. No automatic downgrades, database restore, storage deletion or certificate pruning occurs. See the [license record](../docs/licenses.md#ansible-server-provisioning).

## Local verification

The Ubuntu binary build workflow runs PostgreSQL bootstrap and playbook validation in a parallel Ansible job. Run `bash ansible/tests/check-container.sh` to use the same disposable validation container locally.

`tests/check.sh` requires a disposable Docker container with `NET_ADMIN`, nftables, OpenSSL, Bash, and the pinned controller tools, with this checkout as its working directory. It refuses ordinary host execution. Inside that container:

```sh
JUSTOBOX_VALIDATION_DISPOSABLE=1 bash ansible/tests/check.sh
```

Checks exercise safe/unsafe inventories, actual kernel firewall loading, certificate hostname checks, rendered unit contracts, the existing Certbot hook fixture, and activation after interrupted provisioning through an isolated systemctl fixture. The fixture never controls host services. They do not contact an ACME server or start application services. Native Rust database fixtures own isolated containers and disposable volumes:

```sh
cargo test --locked --test ansible_database -- --ignored --test-threads=1
cargo clippy --locked --all-targets -- -D warnings
```

Actual systemd supervision, second-run convergence, off-host port probes, RustFS artifact compatibility, issuance and renewal require the disposable VM drill with your chosen artifacts and inventory.

## Deploy successful main builds to dev

In GitHub, create an Actions environment named `dev` restricted to the `main` branch, with no required reviewer if deploys should start automatically. Add these environment secrets before merging the workflow:

- `DEV_SSH_USER` is the dedicated non-root deployment account on the dev VM.
- `DEV_SSH_PRIVATE_KEY` is the dedicated deploy key authorized for that account. This key reaches a user with noninteractive sudo on the dev VM. Treat it as a privileged credential.

Add these `dev` environment variables:

- `DEV_SSH_HOST` is the dev VM's DNS hostname, without a scheme or port. The updater also uses it as the hostname in the HTTPS browser origin for migrations.
- `DEV_SSH_KNOWN_HOSTS` contains the dev VM's public OpenSSH host key and hostname. Verify the host key independently through the VM console before adding it.

The dev VM must already be provisioned with the Justobox listeners, database credentials, certificates, and active firewall service. The updater connects on TCP 22, stages the binary and complete web directory from the same verified bundle, applies migrations, restarts the Justobox listeners, and checks HTTP readiness. Host and provider firewall rules are left untouched. The runner must be able to reach the existing SSH endpoint.

The **Deploy to dev** workflow automatically deploys the newest successful `main` push build when its commit matches a pull request merged into `main`. A direct push does not deploy automatically. A newer successful direct push supersedes older builds. To manually select a previous green build, open **Actions > Deploy to dev > Run workflow**, select a branch permitted by the `dev` environment, and enter the build run ID from the build page URL. Select `main` with the recommended environment policy. To test workflow changes, allow the specific trusted branch in the environment deployment branch policy. The selected branch supplies deployment scripts and can access the environment secrets. To build a branch manually, open **Actions > Ubuntu binary build > Run workflow** and select the branch. Once the build passes, use its run ID and select the same branch in **Deploy to dev**. If the branch has moved since the build, build it again before deploying. A successful push build from this repository's `main` is also accepted. The build must still have its `justobox-dev` artifact. A previous binary must be compatible with the current database schema. Deploying it does not reverse migrations. If activation fails, the updater restores the previous executable and web assets and checks the restored listener when the executable has changed. If recovery fails, it retains staging for operator recovery. Roll out schema changes that remain compatible with the previous executable so this recovery can succeed.

If installation, restart, or readiness fails, inspect the failed task and listener logs, correct the cause, and rerun a schema-compatible build.
