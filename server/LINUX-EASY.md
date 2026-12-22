# Shutter server on Linux, step by step

![Shutter on a Linux server, at night](../docs/pictures/linux.png)

This guide is for people who have never set up a server. You copy commands, paste them, and compare what you see. It takes about 30 minutes. If you know Docker, the [technical guide](LINUX.md) is shorter to follow.

At the end, one click in Shutter uploads a screenshot to your own server and copies a link such as `https://ss.example.com/k7Qm2xVb9TaZ.png`.

![You take a screenshot, your server keeps it, you paste the link](../docs/pictures/flow.png)

**The way:** [name](#step-1-point-the-name-to-your-server) · [connect](#step-2-connect-to-your-server) · [Docker](#step-4-install-docker) · [folder and key](#step-5-make-the-folder-for-shutter) · [start](#step-8-start-it) · [Shutter](#step-9-connect-shutter) · [share](#step-10-share-something)

## Before you start

You need three things:

1. **A Linux server on the internet (VPS)** with Ubuntu 22.04, 24.04 or 26.04. Hosting companies rent small ones. Choose Ubuntu when they ask for the system. You need its **IP address** (four numbers like `203.0.113.10`) and the **password** or key; the company shows them on its website or sends them by email.
2. **A domain**, for example `example.com`, from any domain seller.
3. **Shutter** on your Windows computer.

In this guide, replace these two everywhere with your own:

| In this guide | Yours |
| --- | --- |
| `203.0.113.10` | the IP address of your server |
| `ss.example.com` | `ss.` and your domain |

> [!WARNING]
> Everyone who has a link can open that file. Do not upload passwords, bank pages or private messages.

## Step 1: Point the name to your server

1. Sign in on the website where you bought the domain.
2. Open your domain and look for **DNS**, **DNS records** or **Manage DNS**.
3. Click **Add record** (sometimes **Add new record**) and fill in:

   | Field | Enter |
   | --- | --- |
   | Type | `A` |
   | Name or Host | `ss` |
   | Value, Content or Points to | `203.0.113.10` |
   | TTL | leave it as it is |

![The four fields of the DNS record](../docs/pictures/dns.png)

4. If your domain is at Cloudflare, click the orange cloud next to **Proxy status** so that it says **DNS only**.
5. Click **Save**.

Check it: on your Windows computer press the **Windows key**, type `powershell` and press **Enter**. A window with text opens. Type this and press **Enter**:

```
nslookup ss.example.com
```

**You should see** the IP address of your server in the last lines. If not, wait 10 minutes and try again; new names need some time.

## Step 2: Connect to your server

1. In the same PowerShell window type this and press **Enter**. Some companies give another name than `root`, for example `ubuntu`; then use that one.

   ```
   ssh root@203.0.113.10
   ```

2. The first time it asks `Are you sure you want to continue connecting`. Type `yes` and press **Enter**.
3. Type the password and press **Enter**. **Nothing appears while you type the password.** That is normal.

![What the window shows while you connect](../docs/pictures/ssh.png)

**You should see** a line that ends with `#` or `$`. From now on, everything you enter in this window happens on your server.

> [!TIP]
> To paste a command into this window: copy it here, then **click the right mouse button** in the window, then press **Enter**. If a command asks for a password after `sudo`, it is the same password again.

## Step 3: Check that the server is free

```
sudo ss -ltnp | grep -E ':(80|443) '
```

- **Nothing appears:** good, go on with step 4.
- **Lines appear** (with `nginx`, `apache2` or `caddy`): a website already runs on this server. Stop here and use the [technical guide](LINUX.md#https-with-your-own-web-server), otherwise the two get in each other's way.

## Step 4: Install Docker

Docker is the program that runs the Shutter server. These are the commands from the [Docker website](https://docs.docker.com/engine/install/ubuntu/) for Ubuntu. Copy each block as a whole.

First block:

```
sudo apt update
sudo apt install -y ca-certificates curl
sudo install -m 0755 -d /etc/apt/keyrings
sudo curl -fsSL https://download.docker.com/linux/ubuntu/gpg -o /etc/apt/keyrings/docker.asc
sudo chmod a+r /etc/apt/keyrings/docker.asc
```

Second block:

```
sudo tee /etc/apt/sources.list.d/docker.sources <<EOF
Types: deb
URIs: https://download.docker.com/linux/ubuntu
Suites: $(. /etc/os-release && echo "${UBUNTU_CODENAME:-$VERSION_CODENAME}")
Components: stable
Architectures: $(dpkg --print-architecture)
Signed-By: /etc/apt/keyrings/docker.asc
EOF
```

Third block:

```
sudo apt update
sudo apt install -y docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
```

Check it:

```
sudo docker compose version
```

**You should see** `Docker Compose version` and a number.

## Step 5: Make the folder for Shutter

```
sudo mkdir -p /opt/shutter/data
cd /opt/shutter
sudo curl -fsSLO https://raw.githubusercontent.com/kaan0d/shutter/main/server/compose.yml
sudo chown 65532:65532 data
ls
```

**You should see** `compose.yml  data`.

## Step 6: Enter your domain and make the key

Paste the first line, but **change `ss.example.com` to your own name before you press Enter**:

```
echo "DOMAIN=ss.example.com" | sudo tee .env
```

Then paste these three lines. The first makes a secret key, the second lets the server get the certificate for `https` by itself, the third hides the file from other users.

```
echo "SHUTTER_KEY=$(openssl rand -hex 32)" | sudo tee -a .env
echo "COMPOSE_PROFILES=caddy" | sudo tee -a .env
sudo chmod 600 .env
```

**You should see** your domain, a long key and `COMPOSE_PROFILES=caddy`. 
> [!IMPORTANT]
> The key is like a password. Do not show it to anyone.

## Step 7: Open the doors 80 and 443

Browsers reach your server through the ports 80 and 443. Many hosting companies block them until you allow them.

1. Sign in on the website of your hosting company and open your server.
2. Look for **Firewall**, **Security group** or **Network**. If there is nothing like that, go on with step 8.
3. Add two rules for **incoming** (inbound) traffic: **TCP 80** and **TCP 443**, from anywhere (`0.0.0.0/0`).
4. Leave the rule for port 22 as it is; you need it to connect.

## Step 8: Start it

```
sudo docker compose up -d --build
```

This takes a few minutes the first time and shows a lot of text. Wait until the line with `#` or `$` comes back.

**You should see** `Started` at the end, twice.

Now open your browser and go to `https://ss.example.com` (your own name). **You should see** the words `Shutter server`. If the page does not open, wait one minute and reload; the certificate may still be on its way.

![1 the server starts, 2 the browser shows Shutter server](../docs/pictures/started.png)

## Step 9: Connect Shutter

1. In the black window, show the key:

   ```
   sudo grep SHUTTER_KEY /opt/shutter/.env
   ```

   ![Only the part after the equals sign is the key](../docs/pictures/key-linux.png)

2. Select the long text **after** `SHUTTER_KEY=` with the mouse and copy it with **Ctrl+C**. (Press it only while text is selected.)
3. Open **Shutter** on your computer.
4. Click **Settings** at the top, then the **Sharing** tab.
5. Now follow the numbers in the picture:
   - **1** Switch **Share with a link** on.
   - **2** Click **Server address** and enter `https://ss.example.com` (your own name).
   - **3** Click **Secret key**, paste the key with **Ctrl+V** and press **Enter**.
   - **4** Click **Test**.

![The Sharing settings: 1 the switch, 2 the address, 3 the key, 4 Test](../docs/pictures/sharing.png)

**You should see** `It works. The test picture was deleted again.`

Type `exit` and press **Enter** in the black window. You can close it; the server keeps running, also after a restart.

## Step 10: Share something

1. Take a screenshot with Shutter.
2. A small panel appears at the bottom right. Click the **chain** button (**Upload and copy link**).
3. When it says **Link copied**, paste the link anywhere with **Ctrl+V**.

<img src="../docs/pictures/panel.png" width="380" alt="The panel after a screenshot, with the chain button marked">

To take a file back: open **Captures**, click the file with the **right mouse button** and choose **Remove from server**. The link stops working at once.

![The menu of a file in Captures, with Remove from server marked](../docs/pictures/remove.png)

The switches under **What may be uploaded** decide what gets a link button. 
> [!CAUTION]
> **Upload every screenshot** and **Upload every recording** send everything without asking. Leave them off unless you really want that.

## If something does not work

| What you see | What to do |
| --- | --- |
| `ssh` says `Connection timed out` | Check the IP address, and that the server is switched on. |
| `ssh` says `Permission denied` | Wrong password or name. Try again slowly, or `ssh ubuntu@...`. |
| `address already in use` in step 8 | Another website uses the server, see step 3. |
| `set DOMAIN in .env` | You are in the wrong folder, or step 6 is missing. Enter `cd /opt/shutter` and try again. |
| The browser says the page cannot be reached | Check step 7, then step 1: `nslookup` must show the IP address of your server. |
| The browser warns about the certificate | Wait two minutes and reload. If it stays, check steps 1 and 7. |
| Shutter: `The server could not be reached.` | The address must start with `https://`. Open the same address in the browser. |
| Shutter: `The server did not accept the key.` | Copy the key again, without `SHUTTER_KEY=` and without spaces. |
| Shutter: `The storage of the server is full.` | All files together reached 10 GB, or the disk is nearly full. Remove old files. |

To see what the server says, connect again (step 2) and enter:

```
cd /opt/shutter
sudo docker compose logs --tail 50
```

If you ask someone for help, never send them the key or the file `.env`.

## Later

Connect as in step 2 and enter `cd /opt/shutter` first.

| I want to | Enter |
| --- | --- |
| get the newest version | `sudo docker compose up -d --build` |
| switch the server off | `sudo docker compose down` |
| switch it on again | `sudo docker compose up -d` |
| delete files by themselves after 30 days | `echo "SHUTTER_KEEP_DAYS=30" \| sudo tee -a .env`, then switch it on again |
| allow no videos | `echo "SHUTTER_VIDEOS=off" \| sudo tee -a .env`, then switch it on again |

<details>
<summary>Remove everything, with all uploaded files</summary>

```
cd /opt/shutter
sudo docker compose down --rmi all --volumes
cd /
sudo rm -r /opt/shutter
```

Then delete the DNS record from step 1.

</details>
