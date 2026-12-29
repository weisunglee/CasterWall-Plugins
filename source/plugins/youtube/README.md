# YouTube player

[繁體中文](README.zh-TW.md)

Play YouTube videos and live streams in a CasterWall slot. The plugin needs CasterWall 0.7.12 or later. On a Mac it also needs macOS 13 or later.

## Use it

1. Paste or drop a YouTube video link into an empty slot. Links to `youtube.com/watch`, `youtube.com/live` and `youtu.be` work. Channel, search and playlist links do not.
2. Select Play in the player. A video never starts on its own.
3. Use the player for volume and captions. **Mute all** on the stream wall also mutes it.

A start time in the link, such as `t=1m30s`, is used. The slot needs at least 480 × 270 pixels for the player. Some videos cannot be embedded or need you to sign in.

## Known limits

- **Leaving full screen on a Mac:** after a video ends or is paused, the exit full screen button inside the YouTube player does nothing. Move the pointer to the top of the screen and select **Exit Player Full Screen** in the menu bar, or press Esc.
- A player that is hidden or has too little room is unloaded. When it comes back, you may need to select Play again, and it starts from the time in the link.
- After you turn off **Mute all**, a player can stay silent. Check the volume in the player.
- Changing the sound inside the player while **Mute all** is on can let sound through for a moment.
- The wall volume slider and the single-channel audio setting do not control YouTube players.

## Privacy and terms

A visible player contacts YouTube and Google before you select Play. They receive the video ID, start time, IP address, browser details and CasterWall's app ID, and may use cookies and record activity. CasterWall keeps the video ID, start time and slot position on this device until you close the slot or remove the plugin. The plugin has no access to your Twitch account.

The [YouTube Terms of Service](https://www.youtube.com/t/terms) and the [Google Privacy Policy](https://policies.google.com/privacy) apply. This plugin is not made or endorsed by YouTube or Google.
