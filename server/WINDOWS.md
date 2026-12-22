# Shutter server on Windows

For people without a Linux server: `shutter-server.exe` keeps the files on your own computer. Links only open while the computer is on and the program runs, so for links that must always work the [Linux setup](README.md) is better.

## Start it

1. Download [`shutter-server.exe`](https://github.com/kaan0d/shutter/releases/latest/download/shutter-server.exe) and put it in a folder of its own. It needs no installation and no administrator rights. The file is not signed, so SmartScreen may warn.
2. Open it. The window shows where the settings and the files are; the first start makes a secret key.
3. Open `%LOCALAPPDATA%\shutter-server\settings.txt` and copy the text after `SHUTTER_KEY=`.
4. In Shutter: Settings > Sharing. Turn it on, enter `http://127.0.0.1:8090` and the key, then press Test.

Closing the window stops the server. To start it with Windows, press Win+R, enter `shell:startup` and put a shortcut to the program there.

At this point the links only open on your own computer. Choose who else may open them.

## Links for everyone: Cloudflare Tunnel

The tunnel connects from your computer to Cloudflare, so no port of your router is opened and your address stays hidden. You need a Cloudflare account and a domain that is managed there. The files pass through Cloudflare.

1. In the Cloudflare dashboard open Networking > Tunnels, create a tunnel, choose Windows and run the shown command as administrator. ([Guide of Cloudflare](https://developers.cloudflare.com/tunnel/get-started/))
2. Add a route of the type "Published application": your hostname, for example `ss.example.com`, and the service URL `http://localhost:8090`.
3. In `settings.txt` set `SHUTTER_URL=https://ss.example.com` and `SHUTTER_MAX_MB=100`, the limit of the free plan. Leave `SHUTTER_LISTEN` as it is. Start the server again.
4. In Shutter change the server address to `https://ss.example.com` and press Test.

To take everything off the internet, close the server window or delete the route.

**Do not open a port on your router for this.** Your home address would be visible, the connection would not be encrypted, and the computer could be attacked directly.

## Links for your own network

Only for a network where you trust everyone, never for a public one: the connection is not encrypted.

1. In `settings.txt` set `SHUTTER_LISTEN=0.0.0.0:8090` and `SHUTTER_URL=http://192.168.1.20:8090` with the address of this computer (`ipconfig` shows it). Start the server again.
2. When Windows Firewall asks, allow private networks only.
3. Use the same address in Shutter.

## Turn parts off

Change the line in `settings.txt` and start the server again.

| Line | Effect |
| --- | --- |
| `SHUTTER_PICTURES=off` | no pictures |
| `SHUTTER_VIDEOS=off` | no videos and GIFs |
| `SHUTTER_KEEP_DAYS=7` | files are deleted after 7 days |

## Remove it

Close the window, delete the program and its startup shortcut, then the folder `%LOCALAPPDATA%\shutter-server` with the settings and all uploaded files. Delete the tunnel in the Cloudflare dashboard and uninstall `cloudflared`, if you used it.
