# Remote Library: your own music server

Home > Remote Library browses a Subsonic-compatible server you run yourself (Navidrome, Gonic, Airsonic) and plays its
songs on the player. Without a server it shows a demo catalog.

## Set up

1. On the computer running Navidrome, note its address, for example `http://192.168.1.20:4533`. Use the computer's
   address on your home network, not `localhost`. Making a separate Navidrome user for the player is a good idea.
2. Make a folder named `Remote Library` on the SD card (or Internal Storage) and put a file named `server.json` in it:

   ```json
   {
     "url": "http://192.168.1.20:4533",
     "username": "y2",
     "password": "your password",
     "name": "Home Server"
   }
   ```

   `name` is optional; it is what the Remote Library menu shows.
3. Connect the player to the same Wi-Fi as the server and open Home > Remote Library. A changed `server.json` is read
   again each time the menu opens.

## How it works

- The password stays on the card. Each request sends Subsonic's token (MD5 of the password and a fresh salt) instead,
  and the address with the token goes to `curl` on its standard input, never on its command line.
- A song is downloaded as stored on the server (not transcoded) into `Remote Library/.cache` before it plays, so
  Now Playing, seeking and the buttons work as for any song. An album starts as soon as the chosen song is ready; the
  songs after it join the queue as they arrive. The cache keeps the newest 2 GB.
- Remote Library songs are not scrobbled or counted in the play history.
- Errors read as sentences on the menu or the page: a wrong password, a server that doesn't answer, an address that
  isn't a Subsonic server.

For code, the catalog is a `MediaLibraryProvider` (`crates/reborn-core/src/remote_library.rs`). The Subsonic client is
`crates/reborn-platform/src/subsonic.rs`; the demo catalog and the runtime are in `app/reborn/src/remote_library.rs`.
