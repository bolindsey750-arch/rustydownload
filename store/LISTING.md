# Chrome Web Store listing

## Store listing

**Description**

```
Send downloads from Chrome straight to rustydownload, a fast, free and open-source download manager.

• Automatically hand browser downloads to the rustydownload desktop app
• Right-click any link, image, video or audio file to download it with rustydownload
• Choose which file types and sites are captured in the app's settings
• If the app is closed, Chrome downloads as usual

Requires the free rustydownload desktop app:
https://github.com/bolindsey750-arch/rustydownload/releases/latest

To connect, open Settings › Browser in the app, copy the pairing code, and paste it into the extension.

The extension only communicates with the rustydownload app on your own computer. No accounts, no ads and no tracking.
```

**Category:** Tools

**Language:** English

**Images:** `icon-128.png`, `screenshot-1.png` to `screenshot-3.png`, `promo-440x280.png`

**Homepage URL:** https://github.com/bolindsey750-arch/rustydownload

**Support URL:** https://github.com/bolindsey750-arch/rustydownload/issues

## Privacy

**Single purpose**

```
Sends downloads started in the browser to the rustydownload desktop download manager running on the user's computer.
```

**downloads**

```
Detects downloads the user starts so they can be handed to the rustydownload desktop app, and cancels the browser's copy once the app accepts the download.
```

**contextMenus**

```
Adds a "Download with rustydownload" item to the right-click menu for links, media and pages.
```

**storage**

```
Saves the pairing code for the local desktop app and the user's extension preferences.
```

**cookies (optional)**

```
Only requested if the user enables "Share site cookies with the app". Passes the cookies for a download's site to the local desktop app so downloads that require sign-in work.
```

**Host permissions**

```
http://127.0.0.1/* lets the extension talk to the rustydownload desktop app on the user's computer. http://*/* and https://*/* are optional and only requested when the user enables cookie sharing, because reading a site's cookies requires host access.
```

**Remote code:** No, I am not using remote code.

**Data usage:** check **Web history** and **Authentication information**. Both are sent only to the local desktop app.

**Certifications:** check all three.

**Privacy policy URL:** https://github.com/bolindsey750-arch/rustydownload/blob/main/PRIVACY.md

## Test instructions

```
1. Download and run the desktop app from https://github.com/bolindsey750-arch/rustydownload/releases/latest
2. In the app, open Settings › Browser and click Copy next to Pairing code.
3. Open the extension popup, paste the code and click Save.
4. Right-click a link to a .zip file and choose "Download with rustydownload". The app opens a New download dialog.
```
