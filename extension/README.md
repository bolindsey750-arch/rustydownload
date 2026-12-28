# rustydownload browser extension

Install the extension from the [Chrome Web Store](https://chromewebstore.google.com/detail/rustydownload/mdcndebaahldhkfgbhldboegllcegdbf). It works in Chrome, Edge and Brave.

1. In rustydownload, open **Settings › Browser** and copy the pairing code.
2. Click the extension icon, paste the pairing code and press **Save**.

For Firefox, download [rustydownload-extension-firefox.zip](https://github.com/bolindsey750-arch/rustydownload/releases/latest/download/rustydownload-extension-firefox.zip) from the [Releases page](https://github.com/bolindsey750-arch/rustydownload/releases) and extract it. Open `about:debugging#/runtime/this-firefox`, choose **Load Temporary Add-on** and pick `manifest.json` in that folder.

To develop the extension from this folder:

- **Chrome / Edge / Brave:** open `chrome://extensions`, turn on Developer mode, choose **Load unpacked** and pick this folder.
- **Firefox:** first replace `manifest.json` with `manifest.firefox.json`. Then open `about:debugging#/runtime/this-firefox` and choose **Load Temporary Add-on**.

Downloads that match your capture rules go to rustydownload. Right-click any link to send it manually. If rustydownload is closed, the browser downloads as usual.
