# Shutter server on Windows: technical guide

![Shutter on a Windows computer, in the morning](../docs/pictures/windows.png)

`shutter-server.exe` is the same program as the [Linux server](LINUX.md), built for Windows as one file. It stores what Shutter sends on your own computer and answers with a link. New to servers? Use the [step by step guide](WINDOWS-EASY.md). For links that must work all the time, a Linux server is the better choice.

Contents: [Setup](#setup) · [Settings](#settings) · [Public links with Cloudflare Tunnel](#public-links-with-cloudflare-tunnel) · [Your own network](#your-own-network) · [Start with Windows](#start-with-windows) · [Security](#security) · [Troubleshooting](#troubleshooting) · [Remove](#remove) · [Build](#build)

## Setup

1. Download [`shutter-server.exe`](https://github.com/kaan0d/shutter/releases/latest/download/shutter-server.exe) (1.3 MB, x64). No installation, no administrator rights, no Visual C++ files needed. The file is not signed, so SmartScreen may warn; releases have a build proof that `gh attestation verify shutter-server.exe --repo kaan0d/shutter` checks.
2. Start it. The first start creates the settings with a random 256-bit key. The console window is the server: closing it or Ctrl+C stops it.
3. In Shutter: Settings > Sharing, turn it on, enter `http://127.0.0.1:8090` and the key from `settings.txt`, press Test.

```
%LOCALAPPDATA%\shutter-server\
  settings.txt     key, address and limits
  files\           the uploaded files
```

After the start it listens on `127.0.0.1:8090` only. Other computers cannot reach it and Windows Firewall does not ask.

## Settings

Lines `NAME=value` in `settings.txt`; `#` starts a comment. Start the server again after a change. A wrong value stops it with a message that names the setting.

| Name | At first | Meaning |
| --- | --- | --- |
| `SHUTTER_KEY` | random | secret key, at least 24 characters |
| `SHUTTER_URL` | `http://127.0.0.1:8090` | what the links start with |
| `SHUTTER_LISTEN` | `127.0.0.1:8090` | address and port it listens on |
| `SHUTTER_PICTURES` | `on` | `off` refuses PNG, JPG and WebP |
| `SHUTTER_VIDEOS` | `on` | `off` refuses MP4, WebM and GIF |
| `SHUTTER_KEEP_DAYS` | `0` | delete files after this many days, checked every hour; 0 keeps them |
| `SHUTTER_MAX_MB` | `200` | largest file |
| `SHUTTER_MAX_TOTAL_MB` | `10240` | all files together; uploads are refused above it |

The answer to an upload uses `SHUTTER_URL`, no matter which address the upload came through. Shutter only deletes files whose link has the same origin as its server address, so enter the same address in both.

If the environment variable `SHUTTER_KEY` is set, `settings.txt` is ignored and all settings come from the environment, as on Linux. Then `SHUTTER_URL` and `SHUTTER_DATA` (the folder for the files) must be set too.

The HTTP interface, the status codes and the names of the files are the same as [on Linux](LINUX.md#http-interface).

## Public links with Cloudflare Tunnel

![The computer connects outwards to Cloudflare; visitors open the link there](../docs/pictures/tunnel.png)

`cloudflared` runs as a Windows service and connects outwards to Cloudflare, so no port of the router is opened and the home address stays hidden. TLS ends at Cloudflare: Cloudflare can technically see the files. It needs an account and a domain that uses the nameservers of Cloudflare.

1. Dashboard: Networking > Tunnels > Create Tunnel. Choose Windows and run the commands under "Install and Run" in PowerShell as administrator. They contain the token of the tunnel; treat it like a password. ([Cloudflare guide](https://developers.cloudflare.com/tunnel/get-started/))
2. In the tunnel: Routes > Add route > Published application. Hostname `ss.example.com`, service URL `http://localhost:8090`.
3. In `settings.txt`:

   ```
   SHUTTER_URL=https://ss.example.com
   SHUTTER_MAX_MB=100
   ```

   100 MB is the [largest request on the free plan](https://developers.cloudflare.com/support/troubleshooting/http-status-codes/4xx-client-error/error-413/). Leave `SHUTTER_LISTEN` at `127.0.0.1:8090`.
4. Start the server again and enter `https://ss.example.com` in Shutter.

`cloudflared` must reach Cloudflare on port 7844. Do not put Cloudflare Access with a login page in front of the hostname; Shutter and the visitors of a link could not pass it.

Files are sent with `Cache-Control: private, no-cache`, which tells Cloudflare not to keep copies. Do not add a cache rule that overrides this for the hostname, or deleted files stay available.

**Do not forward a port of your router instead.** The program speaks plain HTTP, so the key would travel unencrypted, and your home address and computer would be open to everyone.

## Your own network

Only where you trust everyone: HTTP is not encrypted, and the key can be read on the way.

1. `SHUTTER_LISTEN=0.0.0.0:8090` and `SHUTTER_URL=http://192.168.1.20:8090` with the address of this computer (`ipconfig`). Reserve this address in the router, otherwise it can change and old links break.
2. Allow private networks when Windows Firewall asks, never public ones. The question needs an administrator.
3. Shutter accepts `http` for private IPv4 addresses and `localhost`, not for computer names.

## Start with Windows

Put a shortcut to the program into the folder that `shell:startup` opens (Win+R). It starts after you sign in, with a visible window. While the computer sleeps no link opens; change the sleep setting if needed. `cloudflared` starts by itself as a service.

## Security

- Everyone who has a link can open the file. Links have 12 random letters and digits, and there is no list. The file system of Windows ignores upper and lower case, which leaves about 62 bits.
- `settings.txt` holds the key as plain text. Other normal users of the computer cannot read your profile folder; programs that you start can.
- Only pictures and videos are accepted, recognized by their content. Uploads stop when the disk has less than 1 GB free.
- The server refuses a files folder that contains other files, so that personal pictures never become public by accident.
- **New key:** replace the text after `SHUTTER_KEY=` with at least 24 random characters and start the server again. Or delete `settings.txt`; the next start makes a new file, with all other settings at their first values.
- **Everything offline at once:** close the window.

## Operation

- **Update:** close the window, replace the `.exe`, start it again. Settings and files stay.
- **Backup:** copy `%LOCALAPPDATA%\shutter-server`. The copy contains the key.
- **Move to Linux:** copy the content of `files` to `/opt/shutter/data`, give it to user 65532, and use the same domain and key. The links stay valid.

## Troubleshooting

| Sign | Cause |
| --- | --- |
| `os error 10048` | the port is in use, mostly by a second copy of the server |
| `os error 10013` | Windows reserved the port; choose another in `SHUTTER_LISTEN`, `SHUTTER_URL` and the route |
| an error that names `settings.txt` | a value in this file is wrong; the message says which |
| `502` or a tunnel error page | `cloudflared` runs, but the server does not, or the service URL is wrong |
| `413` below 200 MB | the limit of Cloudflare, see above |
| links start with `127.0.0.1` | `SHUTTER_URL` was not changed, or the server not started again |
| Shutter says the file is on another server | the server address changed after the upload; enter the old one to delete the file |

## Remove

Close the window. Delete the program, its startup shortcut and `%LOCALAPPDATA%\shutter-server` with all uploaded files. If you used the tunnel, run `cloudflared service uninstall` as administrator, and delete the route and the tunnel in the dashboard.

## Build

```
git clone https://github.com/kaan0d/shutter.git
cd shutter\server
cargo test --locked
cargo build --release --locked      # target\release\shutter-server.exe
```

CI builds the program on Windows for every change of the code, starts it without any settings, and uploads, downloads and deletes a picture.
