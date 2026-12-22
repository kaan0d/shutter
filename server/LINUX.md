# Shutter server on Linux: technical guide

![Shutter on a Linux server, at night](../docs/pictures/linux.png)

One Rust program (axum) that stores the screenshots and recordings Shutter sends and answers with a link. Files are the only storage: no database, no accounts, one secret key. New to servers? Use the [step by step guide](LINUX-EASY.md). There is also a program for [Windows](WINDOWS.md).

Contents: [How it works](#how-it-works) · [Setup](#setup) · [HTTPS](#https-with-the-included-caddy) · [Settings](#settings) · [HTTP interface](#http-interface) · [Storage](#storage) · [Security](#security) · [Operation](#operation) · [Troubleshooting](#troubleshooting) · [Without Docker](#without-docker) · [Limits](#limits)

## How it works

```
Shutter ── HTTPS ──> Caddy or your web server ── HTTP ──> shutter-server ──> data/
browser ── HTTPS ──>        (80, 443)              127.0.0.1:8090 or the
                                                   internal Docker network
```

1. Shutter sends `POST /upload` with the key in the `Authorization` header and the file as a form field.
2. The server checks the key before it reads the file, writes the file as `NAME.part` while it counts the bytes, and recognizes the type from the first bytes.
3. It renames the file to its final random name and answers with the link.
4. `GET /NAME.ext` needs no key and supports ranges, so players can seek in videos.

## Setup

Requirements: Linux with [Docker Engine](https://docs.docker.com/engine/install/) and the compose plugin, a few GB of free disk space for the first build and the files, and a domain whose A record (and AAAA, if the machine has IPv6) points to the server. A wrong AAAA record breaks the certificate, so leave it out if you are not sure.

```
sudo mkdir -p /opt/shutter/data
cd /opt/shutter
sudo curl -fsSLO https://raw.githubusercontent.com/kaan0d/shutter/main/server/compose.yml
sudo chown 65532:65532 data        # the container runs as this user

echo "DOMAIN=ss.example.com" | sudo tee .env
echo "SHUTTER_KEY=$(openssl rand -hex 32)" | sudo tee -a .env
sudo chmod 600 .env
```

```
/opt/shutter/
  compose.yml    what runs
  .env           domain, secret key and limits
  data/          the uploaded files
```

### HTTPS with the included Caddy

For a machine without a web server. Caddy gets and renews the certificate from a public authority; ports 80 and 443 (TCP) must be reachable from the internet and unused.

```
echo "COMPOSE_PROFILES=caddy" | sudo tee -a .env
sudo docker compose up -d --build
```

### HTTPS with your own web server

Leave `COMPOSE_PROFILES` out and forward the domain to `127.0.0.1:8090`; `PORT` in `.env` changes the port.

Caddy:

```
ss.example.com {
    reverse_proxy 127.0.0.1:8090
}
```

nginx, inside the `server` block that has your certificate:

```
client_max_body_size 200m;              # not below SHUTTER_MAX_MB
location / {
    proxy_pass http://127.0.0.1:8090;
    proxy_request_buffering off;        # do not store the upload twice
    proxy_read_timeout 300s;
}
```

The links have no path in front of the name, so the server needs a (sub)domain of its own. It cannot run under something like `example.com/shutter/`.

Then start it with `sudo docker compose up -d --build`.

### Check

```
curl https://ss.example.com                 # Shutter server
sudo docker compose ps                      # running
```

In Shutter: Settings > Sharing, turn it on, enter `https://ss.example.com` and the key, press Test. Shutter adds `/upload` to an address without a path. It accepts plain `http` only for `localhost` and private IPv4 addresses.

## Settings

Lines in `/opt/shutter/.env`. Run `sudo docker compose up -d` after a change.

| Name | Default | Meaning |
| --- | --- | --- |
| `DOMAIN` | required | domain of the links, without `https://` |
| `SHUTTER_KEY` | required | secret key, at least 24 characters |
| `COMPOSE_PROFILES` | empty | `caddy` starts the included Caddy |
| `PORT` | `8090` | local port on 127.0.0.1 for your own web server |
| `SHUTTER_PICTURES` | `on` | `off` refuses PNG, JPG and WebP |
| `SHUTTER_VIDEOS` | `on` | `off` refuses MP4, WebM and GIF |
| `SHUTTER_KEEP_DAYS` | `0` | delete files after this many days, checked every hour; 0 keeps them |
| `SHUTTER_MAX_MB` | `200` | largest file |
| `SHUTTER_MAX_TOTAL_MB` | `10240` | all files together; uploads are refused above it |

The program itself also knows `SHUTTER_URL` (what links start with), `SHUTTER_DATA` (folder) and `SHUTTER_LISTEN` (address and port). The compose file and the image set them. A wrong value stops the program with a message that names the setting.

## HTTP interface

| Request | Key | Answer |
| --- | --- | --- |
| `GET /` | no | `200`, the text `Shutter server`; good for monitoring |
| `POST /upload` | yes | `201`, `{"url": "https://ss.example.com/k7Qm2xVb9TaZ.png"}` |
| `GET /NAME.ext` | no | `200`, `206` for a range, `304` if unchanged, or `404` |
| `DELETE /NAME.ext` | yes | `204`, or `404` if there is no such file |

The upload is `multipart/form-data` with the file in the field `file`. The key is the header `Authorization: Bearer KEY`; the key alone, without `Bearer`, works too.

```
curl -H "Authorization: Bearer KEY" -F file=@picture.png https://ss.example.com/upload
curl -X DELETE -H "Authorization: Bearer KEY" https://ss.example.com/k7Qm2xVb9TaZ.png
```

Errors of an upload come as `{"error": "..."}`:

| Code | Reason |
| --- | --- |
| `400` | not a complete form, or no field `file` |
| `401` | wrong or missing key |
| `413` | larger than `SHUTTER_MAX_MB` (or than the limit of your web server) |
| `415` | not a known picture or video, or this kind is switched off |
| `500` | the file could not be written |
| `507` | `SHUTTER_MAX_TOTAL_MB` is reached, or the disk has less than 1 GB free |

Files are sent with `X-Content-Type-Options: nosniff`, `X-Robots-Tag: noindex` and `Cache-Control: private, no-cache`. Browsers therefore ask every time, and a deleted file is gone at once.

## Storage

- `data/NAME.ext`: 12 random letters and digits (about 71 bits) and an extension that comes from the content of the file. The original name is not kept.
- `data/NAME.part`: an upload in progress. A broken upload removes it; leftovers of a crash are deleted after a day.
- `data/.shutter-server`: marks the folder. The server refuses a folder that has other files and no mark, because files with fitting names would become public.

Files may be deleted by hand at any time. The age for `SHUTTER_KEEP_DAYS` is the modification time, so use a copy tool that keeps it when you move the folder.

## Security

- **Links are the only protection of a file.** They cannot be guessed and there is no list, but whoever gets a link can open and pass on the file.
- **The key allows uploading and deleting.** It is compared in constant time and never logged. Use the 64 characters from `openssl rand -hex 32`, not a word of your own. There is no lock after wrong tries; the length of the key is the protection.
- **Content:** only the listed picture and video types are stored, recognized by their first bytes. HTML and SVG are refused, so nobody can place a web page on your domain. The server does not re-encode files, so metadata inside them stays.
- **Container:** user 65532, read-only system, no capabilities, no new privileges, 256 MB of memory, an image that contains only the program. It can write to `data/` and nowhere else.
- **Network:** the port is bound to 127.0.0.1. Docker opens published ports past `ufw`, so do not change it to `0.0.0.0`; the key would then travel unencrypted.
- **Disk:** uploads stop with less than 1 GB free, so that other programs on the machine keep working.

If the key leaks, write a new one into `.env`, run `sudo docker compose up -d` and enter it in Shutter. Old links keep working; look through `data/` for files that are not yours.

## Operation

```
cd /opt/shutter
sudo docker compose logs --tail 50 shutter   # refused uploads and errors
sudo docker compose up -d --build            # update to the newest version
sudo docker compose pull caddy               # newer Caddy, then: up -d
sudo docker compose down                     # stop; files and certificate stay
sudo docker image prune                      # remove old images after updates
```

**Updates** build the current `main` branch. To stay on one state, replace `#main:server` in `compose.yml` with the full hash of a commit you checked: `#HASH:server`. The file `compose.yml` itself is not updated; download it again when a new setting appears here.

**Backup:** `sudo tar -C /opt -czf shutter-backup.tar.gz shutter`. The archive contains the key. To restore, unpack it in `/opt` on a machine with Docker and start it; the certificate is requested again.

**Move:** stop the old server, restore the backup on the new one, change the DNS record, start it. Links stay valid as long as the domain is the same.

**Remove:** `sudo docker compose down --rmi all --volumes`, then delete `/opt/shutter`. This deletes all uploaded files.

## Troubleshooting

| Sign | Cause |
| --- | --- |
| `cannot write to /data` in the log | `data/` does not belong to user 65532: `sudo chown 65532:65532 data` |
| `/data has other files in it` | the folder was used for something else; use an empty one |
| `address already in use` | another web server has 80 or 443, or something else has `PORT` |
| certificate errors in `docker compose logs caddy` | DNS does not point here, a wrong AAAA record, or port 80 or 443 is closed at the hosting company |
| `502` from your web server | the container does not run, or `PORT` does not match |
| `413` although `SHUTTER_MAX_MB` is higher | `client_max_body_size` of nginx, or 100 MB on the free plan of the Cloudflare proxy |
| the build ends with `Killed` or signal 9 | too little memory for the compiler; add swap |
| Test says files cannot be deleted | something in front of the server blocks `DELETE` |

## Without Docker

```
git clone https://github.com/kaan0d/shutter.git
cd shutter/server
cargo build --release --locked
sudo install -m 755 target/release/shutter-server /usr/local/bin/
```

Run it as a user of its own, with `SHUTTER_URL`, `SHUTTER_KEY` and `SHUTTER_DATA` in the environment. Without `SHUTTER_LISTEN` it listens on `127.0.0.1:8080`. It ends cleanly on SIGTERM and SIGINT.

## Limits

- One key for everyone who uploads; there are no separate users and no list of who sent what.
- The size of all files together is checked when an upload starts, so several uploads at the same moment can go a little above it.
- Deleting a file in Explorer does not delete it on the server; deleting it in Shutter asks about both.
- A deleted file is gone from the server, but not from people who saved it.

CI builds the container on Ubuntu for every change of the code, starts it with Caddy, and uploads, downloads and deletes a picture over HTTPS.
