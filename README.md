# PocketKit

A self-hosted web app for notes, shared checklists, clipboard sync and file transfers. Share files or text using expiring links, QR codes or six-digit codes. The Danish interface works on desktop and mobile.

PocketKit runs in one Docker container. SQLite and uploaded files live in `/data`.

## Install

Use Docker Compose v2. Save **one** example as `compose.yaml` in a new directory.

- [Local access](compose.yaml) binds to `http://localhost:8080`.
- [Reverse proxy](compose.proxy.yaml) uses an existing Docker network named `proxy`. Connect the proxy to that network and forward HTTPS traffic to `http://pocketkit:8080`.

Run these commands once in the new directory.

```sh
umask 077
printf 'SETUP_TOKEN=%s\n' "$(openssl rand -hex 32)" > .env
docker compose up -d
```

Open the site. Enter the token from `.env` under **Opsætningsnøgle** and create the administrator account. Keep `.env` private.

## Configuration

Set overrides in [`.env`](.env.example). Run `docker compose up -d` to apply changes.

| Variable | Default | Purpose |
| --- | --- | --- |
| `SETUP_TOKEN` | Required on first run | Random setup secret, at least 16 bytes |
| `QUOTA_MB` | `1024` | Storage per new account in MiB |
| `UPLOAD_MB` | `100` | Maximum upload per transfer in MiB for new accounts |
| `SECURE_COOKIE` | `true` | Require HTTPS cookies. Use `false` only for isolated HTTP testing |
| `LISTEN_IP` | `127.0.0.1` | Host address for the local example |
| `POCKETKIT_IMAGE` | Public `latest` image (Linux AMD64) | Docker image and tag |
| `DATA_DIR` | `/data` | Native process storage directory |
| `BIND` | `0.0.0.0:8080` | Native process listening address |

The Compose examples keep `DATA_DIR` and `BIND` fixed. Storage and upload limits accept integers from 1 to 1048576. Change existing accounts under **Brugere**.

## Update and backup

Keep the same Compose project and volume. Stop PocketKit before backing up the entire `/data` volume. Restore into an empty volume with the same image version.

```sh
docker compose pull pocketkit
docker compose up -d pocketkit
```

Check `/health` for `ok`.
