# YouTube player

[繁體中文](README.zh-TW.md)

Play YouTube videos and live streams in a CasterWall slot. Check the catalog for the minimum CasterWall version. On a Mac it also needs macOS 13 or later.

## Use it

1. Click a YouTube video link in chat, or paste or drop it into an empty slot. Links to `youtube.com/watch`, `youtube.com/live` and `youtu.be` work. Channel, search and playlist links do not.
2. From CasterWall 0.7.18, every visible slot starts by itself. On 0.7.14 to 0.7.17, only one starts at a time, and you select Play for the others. If a video does not start, select Play.
3. Use the player for volume and captions. **Mute all** on the stream wall also mutes it.

A start time in the link, such as `t=1m30s`, is used. The slot needs at least 400 × 200 pixels for the player. 16 slots fit in a window with 1920 × 1008 pixels of content when the channel list is open and chat is closed. Some videos cannot be embedded or need you to sign in.

## Known limits

- **Leaving full screen on a Mac:** after a video ends or is paused, the exit full screen button inside the YouTube player does nothing. Move the pointer to the top of the screen and select **Exit Player Full Screen** in the menu bar, or press Esc.
- A playing video keeps going while another window covers the wall. On macOS, a muted video may pause while covered and resumes automatically when uncovered. A muted live stream may resume behind live. Minimizing or hiding the wall, moving to another desktop or Space, or leaving too little room for the player unloads it. When it comes back, a video can resume near where it left off and a live stream returns to the live edge. If you paused the video or it ended, select Play. After you restart CasterWall, it starts by itself again.
- In rare cases a slot keeps loading and never starts. Close it and add the link again.
- After you turn off **Mute all**, a player can stay silent. Check the volume in the player.
- Changing the sound inside the player while **Mute all** is on can let sound through for a moment.
- The wall volume slider and the single-channel audio setting do not control YouTube players.

## Privacy and terms

A visible player contacts YouTube and Google before playback starts. They receive the video ID, start time, IP address, browser details and CasterWall's app ID, and may use cookies and record activity. CasterWall keeps the video ID, start time and slot position on this device until you close the slot or remove the plugin. The plugin has no access to your Twitch account.

The [YouTube Terms of Service](https://www.youtube.com/t/terms) and the [Google Privacy Policy](https://policies.google.com/privacy) apply. This plugin is not made or endorsed by YouTube or Google.
