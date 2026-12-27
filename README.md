# PocketKit

A small, self-hosted Danish workspace. Axum serves Askama pages and the embedded CSS, JavaScript, icons and translations. SQLite and the file store live together in `/data`. The app needs no outbound network access at runtime.

## Install

Use Docker Engine with BuildKit and Compose v2. From this directory on a fresh install, generate a random bootstrap secret and start the service.

```sh
umask 077
sed "s/^SETUP_TOKEN=.*/SETUP_TOKEN=$(openssl rand -hex 32)/" .env.example > .env
docker compose up -d --build
curl -fsS http://127.0.0.1:8080/health
```

Open the HTTPS site, or use `http://localhost:8080` on the Docker host. Read the token from your private `.env` file and enter it under **Opsætningsnøgle**. Create the first administrator using a password of at least ten characters. Setup is disabled once a user exists. Keep the token secret and keep the database backed up. The token cannot reset an established account.

Use the profile menu → **Brugere** to create users, change storage limits, reset passwords or disable accounts. A password reset signs the affected account out everywhere. Disabling an account also revokes outgoing shares. Install from the browser's app menu or use **Add to Home Screen** in Safari. The PWA requires connectivity and never stores private pages for offline use.

### GitHub Container Registry

The GitHub Actions workflow tests changes on pull requests, pushes to `main`, version tags and manual runs. It checks Rust formatting, Clippy, unit tests and HTTP integration tests. It then builds the Linux amd64 image, runs the Compose restart and restore checks and publishes the tested image on eligible pushes or manual runs. Pull requests never publish.

The workflow uses the built-in GitHub Actions token with package write permission for the image job. It needs no personal token or PocketKit setup secret. Successful builds of `main` update `latest`. A Git tag such as `v0.1.0` publishes that version tag. Each published image also has a `sha-<full commit ID>` tag for rollback.

To use the hosted image, place `compose.yaml` and `.env.example` on your server and create `.env` as above on first install. Set `POCKETKIT_IMAGE=ghcr.io/kirederb-vibing/740092:latest` in `.env`. For private packages, run `docker login ghcr.io -u YOUR_GITHUB_USERNAME` on your server and enter a GitHub personal access token (classic) with only `read:packages` at the password prompt. The GitHub account must have read access to the package. Keep registry credentials out of the application configuration.

Deploy or update with the following commands after a successful workflow run.

```sh
docker compose pull pocketkit
docker compose up -d --no-build
curl -fsS http://127.0.0.1:8080/health
```

Keep your existing `.env` file and Compose project name when updating. Publishing an image does not restart an existing server.

### Prebuilt container

On Linux amd64, the optional image archive lets you deploy without pulling base images or fetching crates. Extract the source archive, put the image archive beside `compose.yaml`, and create `.env` as above. Replace the build command with these commands.

```sh
docker load -i PocketKit-linux-amd64.tar.gz
docker compose up -d --no-build --pull never
```

## Configuration

| Variable | Default | Meaning |
| --- | --- | --- |
| SETUP_TOKEN | required by Compose | Random first-run secret, minimum 16 bytes. An empty database will not start with a missing or shorter token. |
| POCKETKIT_IMAGE | pocketkit:0.1.0 | Compose image name and tag |
| QUOTA_MB | 1024 | Initial logical storage quota per account in MiB |
| UPLOAD_MB | 100 | Initial maximum item size in MiB |
| SECURE_COOKIE | true | Secure, HttpOnly, SameSite=Lax cookie with a 30-day lifetime |
| LISTEN_IP | 127.0.0.1 | Host interface to publish in Compose |
| DATA_DIR | /data | Storage root for native runs |
| BIND | 0.0.0.0:8080 | Internal listening address |

Use integer limits between 1 and 1048576 MiB. Defaults apply to new accounts. Change existing limits in **Brugere**. For isolated HTTP development only, use `SECURE_COOKIE=false` if the browser blocks secure localhost cookies. Use HTTPS for real data and clipboard permissions.

Run a single replica per volume. The process runs as UID and GID 10001. A bind-mounted directory must be writable by that identity. Automatic migrations run before the listener starts. Check `GET /health` for HTTP 200 and `ok`.

### Pangolin

If Newt already uses the external Docker network `proxy`, use [compose.pangolin.yaml](compose.pangolin.yaml) as `compose.yaml` on your server. It pulls the public image and exposes no host ports. On a new installation generate `.env` as shown above. Only `SETUP_TOKEN` is required. Run `docker compose up -d` and set the Pangolin target to `http://pocketkit:8080`. Use the public HTTPS address with `/health` for the health check. For updates, back up your volume, keep the same project, volume and `.env`, and run `docker compose pull pocketkit && docker compose up -d pocketkit`. Database migrations run on startup.

Assign a dedicated HTTPS hostname at the domain root. Point the resource at HTTP port 8080. For a containerized Newt, attach the services to a shared private Docker network and target `http://pocketkit:8080`. Loopback in Newt refers to Newt itself. For a remote connector, bind `LISTEN_IP` to a reachable private interface and firewall it to the connector. Terminate TLS at the proxy, preserve the public host and allow streaming with a request size above the largest configured upload plus multipart overhead. Set timeouts appropriate for large transfers.

PocketKit supplies its own authentication. An additional proxy login wall blocks external guests. For public sharing, let PocketKit handle authentication on this hostname. Avoid logging URLs, cookies, query strings or bodies in upstream logs. URLs can contain secret share or download tokens. No forwarded client IP is trusted.

## Sharing and storage

- **Send** accepts files, pasted images, plain text or a URL. Pick a public link, automatic QR, another device, a registered user or a six-digit code. Note sharing creates an independent, read-only snapshot.
- Select, paste or drop up to 100 files. One file keeps its original format. PocketKit streams multiple files into a single uncompressed ZIP, strips directory paths and disambiguates duplicate names. The upload limit and storage quota apply to the entire archive including its headers.
- **Send → QR-kode (automatisk)** checks the actual encoded size. The QR tool uses the same logic. A short message, URL or tiny single file can be embedded directly. Your PocketKit instance renders the SVG without creating a stored share. Anyone with the direct code has the content indefinitely. Scan embedded files in PocketKit to recover the original bytes. If the payload is too large or contains multiple files, the QR carries a public link valid for 24 hours. An explicit expiry, password or single-use setting always produces a link so the server can enforce it. Revoke links in **Delinger**.
- **Modtag** and the guest page `/receive` accept six-digit codes, pasted PocketKit links on the same origin, camera scans and QR images. Camera access requires HTTPS or localhost and browser permission. The browser decodes frames locally. It only opens same-origin PocketKit shares automatically. The scanner loads the bundled [jsQR 1.4.0](https://github.com/cozmo/jsQR) on demand. The Apache 2.0 license is included in `static/jsqr.min.js`, minified with Terser.
- For six-digit codes compare the displayed control value through a separate trusted channel before approving. Reopen a transfer in **Delinger** to approve, reject or revoke it. Codes expire in five minutes. Approval applies to a single browser claim.
- **Send → Min anden enhed** targets a different signed-in browser session on your account. Rename it in **Indbakke** using the pencil. Only that session can receive the transfer and signing out of it removes pending deliveries. Username transfers reach all sessions of the named user. The bell opens **Indbakke** and updates while the page is active.
- **Modtag → Anmod om filer** creates an upload-only link. Give it a private name, set an optional password and choose an expiry or **Indtil du tilbagekalder linket**. Leave **Kun én brug** off to accept repeated submissions. Uploaders cannot list or download files others sent. Revoke the request in **Delinger** to stop new uploads. Each delivery shows up in **Indbakke** for 24 hours. Dismissing a delivery hides it in the inbox.
- Single-use shares are consumed on text disclosure or when a file response starts. A failed connection after that point needs a new share. Revocation prevents new downloads including issued tickets. Transmitted bytes and downloads already in progress cannot be recalled.
- Requested uploads reach the owner's clipboard for 24 hours. Normal clipboard entries default to 24 hours. Clipboard pages refresh on returning to the tab. Browser clipboard support varies. Non-copyable file types use a private download URL that requires the owner's session. Converting a text clip or small text file creates a plain-text note. For other files, the note records the filename, private link and expiry. It does not extend file retention.
- Logical storage counts text, tasks, lists, snippets, shortcuts and each shared copy. Shared tasks count toward the list owner's quota. Physical file copies are reused across shares. Allow additional disk space for simultaneous uploads, database overhead and backups. Text items are limited to 256 KiB. Expired items become inaccessible immediately and are swept every 30 seconds. Startup also removes abandoned upload files.
- Rate limits are instance-wide, in memory, and reset on process restart. Login allows ten attempts per minute, share passwords ten per minute and transfer claims five every five minutes. At most four uploads and two Argon2id operations run concurrently. Use upstream limits for untrusted high-volume traffic.
- Store data on a trusted or encrypted disk. The server can read stored content. Treat incoming files as untrusted. Files are served as attachments without virus scanning.

## Backup and restore

Run these commands from the Compose project directory. Keep the same Compose project name so the correct named volume is selected. Stop writes for a consistent SQLite, WAL and file backup.

```sh
umask 077
docker compose stop pocketkit
docker compose run --rm --no-deps -T --entrypoint tar pocketkit -C /data -czf - . > pocketkit-backup.tar.gz
tar -tzf pocketkit-backup.tar.gz
docker compose start pocketkit
```

Store the archive and `.env` separately in secure storage. Backups contain active sessions and share secrets. To restore, use an empty volume, for example a fresh Compose project. Keep the old volume until verified. Restore the original app version first.

```sh
docker compose build
docker compose run --rm --no-deps -T --entrypoint tar pocketkit -C /data -xzf - < pocketkit-backup.tar.gz
docker compose up -d
curl -fsS http://127.0.0.1:8080/health
```

For the Pangolin file, pull the original image instead of building and replace the loopback health URL with the public HTTPS address ending in `/health`. Verify login and a private file, then revoke restored sessions and any links that should no longer work. Back up before upgrades and use `docker compose up -d --build` with the new source. Avoid `docker compose down -v` as it deletes volumes.

## Native development and tests

Use Rust 1.93, Cargo and a C compiler for bundled SQLite. Assets and migrations are compiled into the binary. Danish strings live in `static/da.json`.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
set -a
. ./.env
set +a
DATA_DIR=./data BIND=127.0.0.1:8080 cargo run --locked
```

The optional integration tests launch disposable instances on 127.0.0.1 port 39124. Run them sequentially after building. They require Python 3, httpx and, for the browser checks, Playwright with Chromium installed. Set `CHROMIUM` to override `/usr/bin/chromium`. The transfer browser test additionally uses FFmpeg to simulate a camera with a generated QR image. These dependencies are only needed for development.

```sh
python tests/smoke.py
python tests/transfers.py
python tests/audit.py
python tests/browser.py
python tests/transfer_browser.py
python tests/audit_browser.py
```

After building or loading the container image, run `python tests/container.py` to check the non-root deployment, 8 MiB transfers, restart, backup and restore. It uses port 39125 and removes only its disposable, randomly named Compose projects and test volumes.
