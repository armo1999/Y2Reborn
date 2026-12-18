# Spotify on the Y2 (this fork)

This fork adds **Spotify** to Home: Search, Playlists and Liked Songs, browsed with the click wheel
and played on the Y2 itself (headphones or Bluetooth, with your equalizer).

- Browsing and the play/pause/next commands use Spotify's official **Web API** with your own
  Spotify developer app.
- The sound comes from **[Spotify Soloist](https://developer.spotify.com/documentation/soloist)**,
  Spotify's own Connect receiver, which you download yourself (see "Spotify Soloist" below).
  Without it the player falls back to librespot, but Spotify now refuses librespot the keys to its
  songs, so with librespot songs start and stay silent.
- The fallback, **[librespot](https://github.com/librespot-org/librespot)**, an open-source
  Spotify Connect receiver that runs on the player. librespot is not made or approved by Spotify,
  and Spotify's developer terms don't allow it, so use this for yourself only.
- You need **Spotify Premium**. Spotify's Development Mode allows up to **5 accounts** per app.

## 1. Make your Spotify app (once, on a computer or phone)

1. Open <https://developer.spotify.com/dashboard>, sign in with your Spotify account, and choose
   **Create app**.
2. Name and description: anything (for example "My Y2").
3. **Redirect URI**: `https://armo1999.github.io/Y2Reborn/spotify-callback.html` (press Add).
4. Tick **Web API**, accept the terms, and **Save**.
5. Open the app's **Settings** and copy the **Client ID**.
6. Other people who should use it: **User Management**, add their name and Spotify e-mail.

## 2. Turn on the sign-in page (once)

Spotify only sends the browser back to an `https://` page. This fork has a tiny page
(`docs/spotify-callback.html`) that hands the sign-in on to your Y2 on your Wi-Fi.

In this repository on GitHub: **Settings → Pages**, under "Build and deployment" choose
**Deploy from a branch**, branch **spotify**, folder **/docs**, and **Save**. A minute later
<https://armo1999.github.io/Y2Reborn/spotify-callback.html> opens (it says the link did not come
from a Y2 sign-in, which is right when you open it by hand).

## 3. Put your Client ID on the player

1. Copy [`spotify/spotify.example.json`](spotify/spotify.example.json) and name it `spotify.json`.
2. Replace `PASTE_YOUR_CLIENT_ID_HERE` with your Client ID.
3. Connect the Y2 by USB (or use Wi-Fi Share) and put it in a folder named **Spotify** on
   **Internal Storage**: `Spotify/spotify.json`.

`device_name` is the name the Y2 shows in Spotify's device list; keep `Y2` unless you have two.

## 4. Install the Spotify build

Reborn reaches the player only inside a Y2Linux image, so this needs the matching Y2Linux fork
(`spotify` branch, which adds the librespot service) built as described in Y2Linux's
`docs/BUILDING.md`, and flashed with SP Flash Tool using `MT6582_preserve_data_scatter.txt`
(keeps your music and settings). An official Wi-Fi update later replaces this build with the
standard one, without Spotify.

## 5. Connect and sign in (once)

1. On the Y2: Wi-Fi on.
2. On your phone, on the same Wi-Fi: open the **Spotify app**, start any song, tap the **devices**
   icon and choose **Y2**. This signs librespot in (it remembers it). Music now plays on the Y2.
3. On the Y2: **Home → Spotify → Sign In with Your Phone**, scan the code with the phone's camera,
   sign in to Spotify and tap **Agree**. The Y2 says "Signed in to Spotify".

Then: **Search**, **Playlists** or **Liked Songs**, press a song to play it. Previous/Next skip
Spotify songs; Play/Pause pauses Spotify too.

## Spotify Soloist (sound on the Y2)

Soloist may not be passed on, so it is never in the image: each owner downloads it.

1. On developer.spotify.com, open **Soloist**, accept the terms, and **generate an API key**.
   Copy it into a text file named `soloist-key.txt`.
2. From the Soloist downloads page, download the **Linux ARMv7 (32-bit ARM)** build
   (`soloist_release_arm32.tar.gz`).
3. With the Y2 connected to the computer, put both files in **Internal Storage → Spotify**.
   Within a few seconds the player installs Soloist, saves the key, deletes both files and
   notes it in `speaker-log.txt`.
4. Pair once: in the phone's Spotify app (same Wi-Fi), pick **Y2** in the devices list.

A Soloist download stops working 90 days after it was built (the log says so); put a new download
in the Spotify folder, then put `soloist-key.txt` in once more (the pairing brings the computer's device ID, and
Soloist's saved key is tied to the old one). If the phone never lists the Y2, pair on a computer instead
(`soloist --pair --data-dir soloist-data`) and copy the `soloist-data` folder into the Spotify
folder.

## Good to know

- Spotify shows the songs of your **own** playlists only (a Spotify rule since February 2026).
  Playlists made by others still play: open one and choose **Play**.
- A search shows at most 10 songs, 10 albums and 10 playlists (Development Mode limit).
- Seeking within a Spotify song isn't supported yet.
- Tokens are kept only on the player (`/data/reborn/state/spotify.json`, readable by root only);
  librespot's sign-in is in `/data/reborn/librespot`.

## How it fits together

| Part | Where |
| --- | --- |
| Web API client, sign-in page, librespot's sound | `crates/reborn-platform/src/spotify/` |
| Requests, playing, Now Playing | `app/reborn/src/spotify.rs` |
| Screens | `crates/reborn-ui/src/pages/spotify.rs` |
| Redirect page | `site/spotify-callback.html` |
| librespot package and service | Y2Linux `buildroot/package/librespot/` |
