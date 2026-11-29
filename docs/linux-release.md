# Ubuntu binary releases

Before pushing a tag for external distribution, select Justobox's own license as
described in [Licensing](licenses.md).

Before tagging a routine release, check the Ubuntu binary build on `main` for
the commit you intend to release. Main CI runs the TypeScript checks, HTTP and
browser acceptance tests, Clippy with warnings denied, and Cargo tests.

Push a version tag such as `v0.1.0` on the commit you want to release. The tag
workflow can also package a hotfix while main CI is pending or failing. It
builds the optimized Ubuntu 24.04 x86-64 package and publishes these assets to
the GitHub release:

- `justobox-server-ubuntu-24.04-x86_64.tar.gz` contains `justobox-server`, the
  `web/` folder of published browser assets, and third-party notices.
- `justobox-server-ubuntu-24.04-x86_64.tar.gz.sha256` verifies the archive with
  `sha256sum --check`.

Run `bash scripts/release-linux.sh` from the repository root on Ubuntu 24.04
x86-64 to build the same package locally under `target/linux-release/`. It
requires Node.js 18+ with the pinned `tests/ui` toolchain to export `web/`
before the release build. Use the package only after the script exits
successfully. A failed local build can leave an earlier package in that directory.
The workflow uses GitHub's built-in `GITHUB_TOKEN` to publish.

## Deploying the binary with its web folder

The server serves its browser pages and scripts only from a published web
folder; it no longer embeds them. Extract the archive and keep `web/` beside
the binary, which is also the default location it looks for:

```bash
tar -xzf justobox-server-ubuntu-24.04-x86_64.tar.gz
JUSTOBOX_DB_PASSWORD_FILE=/path/to/runtime.password ./justobox-server
```

Without `JUSTOBOX_WEB_DIR` set, the server looks for a `web` directory next to
the executable. Set `JUSTOBOX_WEB_DIR` to link a folder placed anywhere else.
If the folder is missing at startup, the server exits and names the configured
location together with the export command (`node scripts/export-web.mjs`) that
re-publishes it. The Docker image deploys the same folder at
`/usr/share/justobox/web`, and the Ansible role installs it at
`/usr/local/lib/justobox/web` through `justobox_web_source`.

## SSH credentials for a future dev deployment

The release workflow publishes to GitHub. For an SSH deployment to
`dev.justobox.com`, create a GitHub Actions environment named `dev` and
configure:

| Kind | Name | Value |
| --- | --- | --- |
| Environment secret | `DEV_SSH_PRIVATE_KEY` | Dedicated Ed25519 deployment private key, including its header and footer |
| Environment variable | `DEV_SSH_HOST` | `dev.justobox.com` |
| Environment variable | `DEV_SSH_USER` | Dedicated non-root deployment account on the VPS |
| Environment variable | `DEV_SSH_KNOWN_HOSTS` | Verified OpenSSH known_hosts entry for `dev.justobox.com` |

Install the deployment key's public half in that account's
`~/.ssh/authorized_keys`. Obtain the server host public key through the VPS
console or another trusted channel and keep strict host-key checking enabled
when wiring the deployment job.
