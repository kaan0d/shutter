# Shutter server on Windows, step by step

![Shutter on a Windows computer, in the morning](../docs/pictures/windows.png)

This guide is for people who have never set up a server. It says what to click and what you should see. If you know tunnels and ports, the [technical guide](WINDOWS.md) is shorter to follow.

![You take a screenshot, your server keeps it, you paste the link](../docs/pictures/flow.png)

The guide has two parts:

- **Part A** (5 minutes) starts the server. The links then only open **on your own computer**. That is good for trying it out.
- **Part B** (about 30 minutes) makes links that open **for everyone**. You need a free Cloudflare account and a domain such as `example.com`.

> [!WARNING]
> - Links only open while your computer is on, awake, and the server window is open. If your links must always work, rent a small Linux server and use the [Linux guide](LINUX-EASY.md).
> - After part B, everyone who has a link can open that file. Do not upload passwords, bank pages or private messages.
> - Never open a port on your router for this, even if a video on the internet says so. Part B works without it.

## Part A: Start the server

### Step 1: Download it

1. Click this link: [shutter-server.exe](https://github.com/kaan0d/shutter/releases/latest/download/shutter-server.exe)
2. Open your **Downloads** folder.
3. Make a new folder, for example `Shutter server` in your **Documents**, and move the file there.

### Step 2: Open it

1. Double-click **shutter-server**.
2. Windows may show a blue window, **Windows protected your PC**, because the file is not signed. Only if you downloaded it from the link above: click **More info**, then **Run anyway**.

**You should see** a black window with `Shutter server`, an address, and two folders. Leave this window open: **closing it switches the server off.**

![The window of the running server](../docs/pictures/window.png)

Check it: open your browser and go to `http://127.0.0.1:8090`. **You should see** the words `Shutter server`.

### Step 3: Copy the key

1. Press **Windows key + R**. A small window opens at the bottom left.
2. Enter this and click **OK**:

   ```
   %LOCALAPPDATA%\shutter-server
   ```

3. Double-click **settings**. It opens in Notepad.
4. Find the line that starts with `SHUTTER_KEY=`. Select everything **after** the `=` and press **Ctrl+C**.

![1 the Run window, 2 the key in the settings](../docs/pictures/key-windows.png)

> [!IMPORTANT]
> The key is like a password. Do not show it to anyone.

### Step 4: Connect Shutter

1. Open **Shutter**.
2. Click **Settings** at the top, then the **Sharing** tab.
3. Now follow the numbers in the picture:
   - **1** Switch **Share with a link** on.
   - **2** Click **Server address** and enter `http://127.0.0.1:8090` (the picture shows another address).
   - **3** Click **Secret key**, paste the key with **Ctrl+V** and press **Enter**.
   - **4** Click **Test**.

![The Sharing settings: 1 the switch, 2 the address, 3 the key, 4 Test](../docs/pictures/sharing.png)

**You should see** `It works. The test picture was deleted again.`

### Step 5: Share something

1. Take a screenshot with Shutter.
2. A small panel appears at the bottom right. Click the **chain** button (**Upload and copy link**).
3. When it says **Link copied**, paste the link into your browser with **Ctrl+V**. The picture opens.

<img src="../docs/pictures/panel.png" width="380" alt="The panel after a screenshot, with the chain button marked">

This link works only on your computer. For links that you can send to others, go on with part B.

## Part B: Links for everyone

Cloudflare is a company that stands between your computer and the internet. A small program on your computer connects to Cloudflare, and Cloudflare shows your files to visitors. Nobody sees your home address, and nothing on your router changes. The files pass through Cloudflare on their way.

![Your computer calls out to Cloudflare; your friend opens the link there](../docs/pictures/tunnel.png)

In this part, replace `example.com` with your own domain.

### Step 6: Make a Cloudflare account

1. Open [dash.cloudflare.com/sign-up](https://dash.cloudflare.com/sign-up).
2. Enter your email address and a new password, and create the account.
3. Open the email from Cloudflare and click the link in it.

### Step 7: Add your domain

**You have no domain yet:** Cloudflare sells them too, see [its guide](https://developers.cloudflare.com/registrar/get-started/register-domain/). Buy one there and go on with step 8.

**You already have a domain somewhere else:**

1. Open [dash.cloudflare.com](https://dash.cloudflare.com), go to **Domains** and click **Onboard a domain**.
2. Enter your domain, for example `example.com`, and click **Continue**.
3. Choose the **Free** plan.
4. Cloudflare shows the DNS records it found. **If you already use this domain for a website or email, compare them with the records at your domain seller** and add what is missing, otherwise your website or email can stop working.
5. Cloudflare shows two **nameservers**. Sign in where you bought the domain, look for **Nameservers**, and replace the old ones with these two.
6. Wait until Cloudflare shows the domain as **Active**. This can take some hours; Cloudflare sends an email.

### Step 8: Make the tunnel

1. In the Cloudflare dashboard click **Networking**, then **Tunnels**.
2. Click **Create Tunnel**.
3. Enter a name, for example `shutter`, and click **Create Tunnel**.
4. Under **Setup Environment** choose **Windows** (and **64-bit**, if it asks).
5. Cloudflare shows commands under **Install and Run**. They contain a secret of your account: do not show them to anyone.
6. Press the **Windows key**, type `powershell`, click **Run as administrator** on the right, and click **Yes**.
7. Copy the commands from the Cloudflare page, one after the other. Paste each into the blue or black window with the **right mouse button** and press **Enter**.
8. Go back to the Cloudflare page and wait until the tunnel is connected. Click **Continue**.

**You should see** your tunnel in the list with the word **Healthy**. From now on it starts together with Windows.

### Step 9: Give it a name

1. Click your tunnel in the list.
2. Under **Routes** click **Add route**, then **Published application**.
3. Under **Hostname** enter `ss` as the subdomain and choose your domain from the list.
4. For **Service URL** enter `http://localhost:8090`
5. Click **Add route**.

![The fields of the published application](../docs/pictures/route.png)

**You should see**, when you open `https://ss.example.com` (your own name) in the browser, the words `Shutter server`. It can take a minute.

### Step 10: Tell the server its new name

1. Press **Windows key + R**, enter `%LOCALAPPDATA%\shutter-server`, click **OK** and double-click **settings**.
2. Change these two lines. Do not put a `#` in front of them.

   ```
   SHUTTER_URL=https://ss.example.com
   SHUTTER_MAX_MB=100
   ```

3. Do **not** change the line `SHUTTER_LISTEN`.
4. Press **Ctrl+S** and close Notepad.
5. Close the black server window and double-click **shutter-server** again.

**You should see** your new address in the server window.

### Step 11: Tell Shutter

1. In Shutter click **Settings**, then **Sharing**.
2. Change **Server address** to `https://ss.example.com`. The key stays the same.
3. Click **Test**.

**You should see** `It works. The test picture was deleted again.` Take a screenshot, click the **chain** button and open the link on your phone with Wi-Fi switched off. If the picture opens, everything is done.

## Start the server together with Windows

1. Open the folder with **shutter-server**.
2. Click the file with the **right mouse button**. In Windows 11 click **Show more options**. Then click **Create shortcut**.
3. Press **Windows key + R**, enter `shell:startup` and click **OK**. A folder opens.
4. Move the new shortcut into this folder.

Also stop the computer from falling asleep: open **Settings**, **System**, **Power** (on laptops **Power & battery**), and set sleep to **Never** while plugged in.

## Take files back, or stop everything

![The menu of a file in Captures, with Remove from server marked](../docs/pictures/remove.png)

- **One file:** in Shutter open **Captures**, click the file with the **right mouse button** and choose **Remove from server**. The link stops working at once.
- **Everything, right now:** close the black server window. No link opens any more.
- **No more link buttons:** in Shutter, **Settings**, **Sharing**, switch **Share with a link** off.
- **Only some kinds:** the switches under **What may be uploaded** do that for screenshots and recordings.

> [!CAUTION]
> **Upload every screenshot** and **Upload every recording** send everything without asking. Leave them off unless you really want that.

## If something does not work

| What you see | What to do |
| --- | --- |
| The server window says something about the address and `Press Enter to close` | The server already runs in another window. Look for it in the taskbar. |
| The window names `settings.txt` and an error | A line was changed wrongly. Correct it, or delete the file `settings`; the next start makes a new one **with a new key**. |
| Shutter: `The server could not be reached.` | Is the server window open? Does the address open in the browser? |
| Shutter: `The server did not accept the key.` | Copy the key again, without `SHUTTER_KEY=` and without spaces. |
| Shutter: `The file is too large for the server.` | The free plan of Cloudflare takes files up to 100 MB. Cut the video in Shutter. |
| The browser shows a Cloudflare error page | Cloudflare works, but does not reach your server. Open the server window, and check that the Service URL of step 9 is `http://localhost:8090`. |
| The tunnel is not **Healthy** | Restart the computer. If it stays, run the commands of step 8 again. |
| Links start with `http://127.0.0.1` | Step 10 is missing, or the server was not started again. Upload the file again afterwards. |

If you ask someone for help, never send them the key, the file `settings` or the commands of Cloudflare.

## Remove it

1. Close the server window.
2. Press **Windows key + R**, enter `shell:startup` and delete the shortcut, if you made one.
3. Delete the folder with **shutter-server**.
4. Press **Windows key + R**, enter `%LOCALAPPDATA%` and delete the folder **shutter-server**. **All uploaded files are in it.**
5. If you did part B: open PowerShell as administrator (step 8) and enter `cloudflared service uninstall`. Then delete the route and the tunnel in the Cloudflare dashboard.
