# Streamer.bot rewards

[繁體中文](README.zh-TW.md)

<img src="images/channel-points-2x.png" width="320" alt="Control the stream wall with channel points. Show slot numbers: no text, numbers appear for 3 seconds. Add channel: type username 2 to put that channel in slot 2. Remove stream: type 3 to clear slot 3. Swap slots: type 1 3 to swap slots 1 and 3. Larger slot: type 2 and slot 2 grows while the others stay visible. Enlarge slot: type 2 and slot 2 fills the whole view. Restore layout: no text, ends both of the above. Focus slot: type 2 to select slot 2. Set volume: type 1 50 to set slot 1 to 50%. Switch layout: type 5 for 6 slots. Layout numbers 1 to 13 give 1, 2, 3, 4, 6, 8, 9, 12, 16, 25, 36, 49 and 64 slots. Type a space between the two parts, as in 1 3.">

The streamer is watching several Twitch streams side by side in an app called CasterWall. That screen is the stream wall, and each position on it is a slot with a number. You can change the wall with your channel points.

## How to redeem

1. Click the channel points icon at the bottom left of the Twitch chat.
2. Choose a reward from the table below. The streamer decides which ones are available and what they cost.
3. If the reward asks for text, type it as in the example.
4. Click the purple button to spend the points.

Not sure which number a slot has? Redeem **Show slot numbers** first.

## Rewards

| Reward | What to type | Example | Result |
| --- | --- | --- | --- |
| **Show slot numbers** | Nothing | | Every slot shows its number for 3 seconds |
| **Add channel** | Channel name, then a slot number | `shroud 2` | shroud's stream goes into slot 2 and replaces the stream there. Without a slot number, it goes into a free slot. If the wall is full, the wall gets more slots, up to 64 |
| **Remove stream** | Slot number | `3` | Slot 3 becomes empty |
| **Swap slots** | Two slot numbers | `1 3` | The streams in slots 1 and 3 change places |
| **Larger slot** | Slot number | `2` | The stream in slot 2 gets bigger and the others stay visible. It moves to the first slot, so its number changes |
| **Enlarge slot** | Slot number | `2` | The stream in slot 2 fills the whole CasterWall window |
| **Restore layout** | Nothing | | Ends **Larger slot** and **Enlarge slot** |
| **Focus slot** | Slot number | `2` | Selects slot 2. The streamer's chat panel may switch to that channel |
| **Set volume** | Slot number, then a volume from 0 to 100 | `1 50` | Slot 1 plays at volume 50. 0 is silent |
| **Switch layout** | Layout number | `5` | The wall changes to 6 slots |

Put a space between the two parts, as in `1 3`. For a channel, use the name in its Twitch address: `shroud` for `twitch.tv/shroud`.

## Layout numbers

For **Switch layout**, type the number in the top row. The bottom row shows how many slots you get.

| Type | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Slots | 1 | 2 | 3 | 4 | 6 | 8 | 9 | 12 | 16 | 25 | 36 | 49 | 64 |

## Nothing happened?

- **The slot is not there.** On a wall with 4 slots, slot 5 does nothing. **Focus slot**, **Enlarge slot** and **Larger slot** do nothing on an empty slot either.
- **The slot is locked.** The streamer can lock a slot. You cannot remove, replace or swap the stream in it.
- **The layout is locked.** The streamer can turn on **Lock layout** to keep the number of slots as it is. **Switch layout** then does nothing, and **Add channel** without a slot number adds nothing when no slot is free.
- **Patrol is on.** Patrol is a mode in which CasterWall changes the streams by itself. Until the streamer ends it, only **Show slot numbers**, **Switch layout** and leaving **Enlarge slot** with **Restore layout** work.
- **The text has the wrong format.** Common causes are a missing space, an extra word, a display name instead of the name in the address, or a number outside the range. Check the space in **Add channel**: `shroud2` adds a channel called shroud2 instead of putting shroud in slot 2.
- **Set volume or Larger slot does not work with the streamer's player.** Both need CasterWall's built-in player and do nothing with the official Twitch player. **Larger slot** also needs a layout of 2 to 36 slots.
- **CasterWall is not connected.** If no reward works, ask the streamer to check that CasterWall and Streamer.bot are running and connected.

## For streamers

**Image for a Twitch panel.** Download [channel-points.png](images/channel-points.png), or [the Traditional Chinese version](images/channel-points.zh-TW.png). They are 320 × 600 pixels. The files with `-2x` in the [images folder](images) are twice that size, for places that show larger images.

1. Open your channel page on Twitch. When you are offline, go to its **About** section.
2. Turn on **Edit Panels** and click **+**.
3. Add the image. To let viewers open this guide from it, use `https://github.com/weisunglee/CasterWall-Plugins/blob/main/source/plugins/streamerbot/README.md` as the image link.
4. Click **Submit**, then turn off **Edit Panels**.

Twitch shrinks images that are over its size limit. Its help pages agree on a maximum width of 320 pixels but not on the height: [one](https://help.twitch.tv/s/article/how-to-edit-info-panels) says 600 pixels and [another](https://help.twitch.tv/s/article/channel-page-setup) says 300. After you save, check that the text in the panel is still readable.

**Reward titles.** The image and the table use the default titles. If a reward has another title on Twitch, enter the same title in CasterWall under Settings → Plugins → Streamer.bot rewards. Otherwise the reward does nothing. Tell your viewers about the new title, because the image still shows the default one.

**Points.** CasterWall does not refund points, even when a redemption does nothing. Twitch returns the points when you or a moderator [reject the redemption in the rewards queue](https://help.twitch.tv/s/article/channel-points-guide).

**Several stream walls.** Slot numbers continue on the next open wall, while **Switch layout** and **Add channel** without a slot number only change the main window.

**Setup.** [Set up the rewards](SETUP.md) with Streamer.bot and CasterWall. **Larger slot**, and **Enlarge slot** in a single redemption, need CasterWall 0.7.10 or later.
