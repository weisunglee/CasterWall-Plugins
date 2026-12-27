# Set up the Streamer.bot rewards

[繁體中文](SETUP.zh-TW.md) · [Viewer guide](README.md)

You need CasterWall and Streamer.bot running on the same computer.

## 1. Add the plugin

In CasterWall, open Settings → Plugins and install **Streamer.bot rewards** from the list. You can also [download the file](https://github.com/weisunglee/CasterWall-Plugins#download-plugins) and choose **Add plugin**. Restart CasterWall if it asks you to.

## 2. Prepare Streamer.bot

1. [Download Streamer.bot](https://streamer.bot/downloads) and extract the ZIP. On Windows, run `Streamer.bot.exe`.
2. Sign in to Twitch with the account of your channel.
3. Open **Servers/Clients → WebSocket Server**, turn on **Auto Start** and click **Start Server**. Keep **Address** at `127.0.0.1` and **Endpoint** at `/`.

## 3. Connect CasterWall

In Settings → Plugins, select **Streamer.bot rewards**.

- **Port** must be the same as in Streamer.bot. The default is 8080.
- **Password** is only needed when **Authentication** is on in Streamer.bot.
- Turn on **Connect to Streamer.bot**. The status changes to **Connected**.

## 4. Create the rewards on Twitch

Create a custom reward for each action you want to offer, with the title from the [reward table](README.md#rewards). For every reward that takes text, turn on **Require Viewer to Enter Text**. You do not need to create actions in Streamer.bot.

The titles must match the ones in the plugin's settings. Capital letters and spaces at either end do not matter. The default titles work in both English and Traditional Chinese. To turn off a reward, clear its title in the settings.

## 5. Try it

Send a test redemption of **Show slot numbers** from Streamer.bot. The numbers appear on the wall for 3 seconds.

If nothing happens, look at the status in Settings → Plugins. After **Connected**, it gives the reason the last redemption was not carried out, such as a title that matches no reward or missing text. If it only says **Connected**, see [Nothing happened?](README.md#nothing-happened).
