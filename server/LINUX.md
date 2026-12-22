# Shutter server on Linux

Keeps the screenshots and recordings that Shutter sends and answers with a link. One small Rust program (axum) in a container, for your own Linux server; no database and no accounts, only one secret key. There is also a program for [Windows](WINDOWS.md).

## Features

- **Links:** 12 random letters and digits, so they cannot be guessed. There is no list of files. Anyone who has a link can open it.
- **Files:** PNG, JPG, GIF, WebP, MP4 and WebM, recognized by their content, not by their name.
- **Limits:** size of one file, size of everything together, and optional deletion after some days. Uploads stop while the disk has less than 1 GB free.
- **Container:** runs without root rights and with a read-only system; it can only write to `data/`.

## Setup

You need a Linux server with [Docker](https://docs.docker.com/engine/install/) and its compose plugin, and a domain such as `ss.example.com` whose DNS record (A, and AAAA if you use IPv6) points to the server.

**1. Make the folder and get the compose file**

```
sudo mkdir -p /opt/shutter/data
cd /opt/shutter
sudo curl -fsSLO https://raw.githubusercontent.com/kaan0d/shutter/main/server/compose.yml
sudo chown 65532:65532 data
```

**2. Write the settings**, with your own domain in the first line. The second command makes the secret key.

```
echo "DOMAIN=ss.example.com" | sudo tee .env
echo "SHUTTER_KEY=$(openssl rand -hex 32)" | sudo tee -a .env
sudo chmod 600 .env
```

**3. Choose how HTTPS works**

- *No web server on the machine yet:* let the included Caddy do it. It gets and renews the certificate by itself and needs ports 80 and 443 open.

  ```
  echo "COMPOSE_PROFILES=caddy" | sudo tee -a .env
  ```

- *nginx, Caddy or another web server is already there:* skip that line and forward the domain to `127.0.0.1:8090`.

  Caddy:

  ```
  ss.example.com {
      reverse_proxy 127.0.0.1:8090
  }
  ```

  nginx, inside the `server` block that has your certificate:

  ```
  client_max_body_size 200m;
  location / {
      proxy_pass http://127.0.0.1:8090;
      proxy_request_buffering off;
  }
  ```

**4. Start it.** The first start compiles the program, which takes a few minutes.

```
sudo docker compose up -d --build
curl https://ss.example.com
```

The last command must answer `Shutter server`.

**5. Connect Shutter:** Settings > Sharing. Turn it on, enter `https://ss.example.com` and the key (`sudo grep SHUTTER_KEY .env` shows it), then press Test.

The folder now looks like this:

```
/opt/shutter/
  compose.yml    what runs
  .env           domain, secret key and limits
  data/          the uploaded files
```

## Settings

Lines in `.env`; run `sudo docker compose up -d` after a change.

| Name | Default | Meaning |
| --- | --- | --- |
| `DOMAIN` | | domain of the links |
| `SHUTTER_KEY` | | secret key, at least 24 characters |
| `SHUTTER_PICTURES` | on | `off` refuses pictures |
| `SHUTTER_VIDEOS` | on | `off` refuses videos and GIFs |
| `SHUTTER_KEEP_DAYS` | 0 | delete files after this many days, 0 keeps them |
| `SHUTTER_MAX_MB` | 200 | largest file |
| `SHUTTER_MAX_TOTAL_MB` | 10240 | all files together; uploads are refused above it |
| `PORT` | 8090 | local port for your own web server |

## Commands

```
cd /opt/shutter
sudo docker compose logs --tail 50 shutter   # what happened
sudo docker compose up -d --build            # update to the newest version
sudo docker compose down                     # stop; the files stay
sudo rm /opt/shutter/data/NAME.png           # delete one file by hand
```

Backup: copy `/opt/shutter`. Remove: `sudo docker compose down --rmi all --volumes`, then delete the folder.

If the key leaks, write a new one into `.env`, run `sudo docker compose up -d` and enter it in Shutter. Old links keep working.

## Interface

```
curl -H "Authorization: Bearer KEY" -F file=@picture.png https://ss.example.com/upload
{"url":"https://ss.example.com/k7Qm2xVb9TaZ.png"}

curl -X DELETE -H "Authorization: Bearer KEY" https://ss.example.com/k7Qm2xVb9TaZ.png
```

## Limits

- One key for everyone who uploads; there are no separate users.
- A deleted file is gone from the server, but not from people who saved it.
- Deleting a file in Explorer does not delete it on the server; deleting it in Shutter asks about both.
