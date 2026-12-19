use super::*;

fn dir(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("reborn-subsonic-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

/// A stand-in curl: records argv and its config (stdin); answers with `reply`, written to the
/// config's `output` file when it names one.
fn fake_curl(root: &Path, reply: &str) -> String {
    let script = root.join("curl");
    fs::write(root.join("reply"), reply).unwrap();
    fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$@\" > {r}/argv\ncat > {r}/config\n\
             out=$(sed -n 's/^output = \"\\(.*\\)\"$/\\1/p' {r}/config)\n\
             if [ -n \"$out\" ]; then cat {r}/reply > \"$out\"; else cat {r}/reply; fi\n",
            r = root.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script.display().to_string()
}

fn config() -> ServerConfig {
    ServerConfig::parse(
        r#"{"url": "http://192.168.1.20:4533/", "username": "y2 user", "password": "s3cret&pw"}"#,
    )
    .unwrap()
}

fn client(root: &Path, reply: &str) -> Client {
    Client {
        curl: fake_curl(root, reply),
        ..Client::new(config(), root.join("cache"))
    }
}

fn ok(body: &str) -> String {
    format!(r#"{{"subsonic-response":{{"status":"ok","version":"1.16.1",{body}}}}}"#)
}

#[test]
fn server_json_needs_an_address_and_a_user() {
    let c = config();
    assert_eq!(c.url, "http://192.168.1.20:4533");
    assert_eq!(c.name, "192.168.1.20");
    let named = ServerConfig::parse(
        r#"{"url":"https://music.example.org","username":"a","password":"b","name":"Home"}"#,
    )
    .unwrap();
    assert_eq!(named.name, "Home");
    for bad in [
        r#"{"url":"music.local","username":"a","password":"b"}"#,
        r#"{"url":"http://x","username":"","password":"b"}"#,
        r#"{"url":"http://x"}"#,
        "not json",
    ] {
        assert!(ServerConfig::parse(bad).is_err(), "{bad}");
    }
    assert!(
        !format!("{c:?}").contains("s3cret"),
        "the password stays out of logs"
    );
}

#[test]
fn the_first_storage_with_a_server_json_wins() {
    let root = dir("find");
    let (sd, internal) = (root.join("sd"), root.join("internal"));
    assert!(find_config(&[sd.clone(), internal.clone()]).is_none());
    fs::create_dir_all(internal.join(FOLDER)).unwrap();
    fs::write(
        internal.join(FOLDER).join(CONFIG),
        r#"{"url":"http://nas:4533","username":"a","password":"b"}"#,
    )
    .unwrap();
    let (found, folder) = find_config(&[sd.clone(), internal.clone()]).unwrap();
    assert_eq!(
        (found.unwrap().name, folder),
        ("nas".into(), internal.join(FOLDER))
    );
    fs::create_dir_all(sd.join(FOLDER)).unwrap();
    fs::write(sd.join(FOLDER).join(CONFIG), "{").unwrap();
    let (found, _) = find_config(&[sd, internal]).unwrap();
    assert!(found.is_err(), "a broken file is shown, not skipped");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn requests_sign_with_a_salted_token_kept_off_the_command_line() {
    let root = dir("sign");
    let c = client(&root, &ok(r#""searchResult3":{}"#));
    assert!(c.search("neon grid").unwrap().is_empty());
    let argv = fs::read_to_string(root.join("argv")).unwrap();
    assert!(argv.contains("--config -") && !argv.contains("rest/") && !argv.contains("s3cret"));
    assert!(argv.contains("--proto =http,https"));
    let config = fs::read_to_string(root.join("config")).unwrap();
    assert!(!config.contains("s3cret"), "{config}");
    let url = config
        .trim()
        .strip_prefix("url = \"")
        .unwrap()
        .strip_suffix('"')
        .unwrap();
    assert!(url.starts_with("http://192.168.1.20:4533/rest/search3?u=y2%20user&t="));
    assert!(url.contains("&query=neon%20grid&") && url.contains("&f=json"));
    let param = |k: &str| {
        url.split(['?', '&'])
            .find_map(|p| p.strip_prefix(&format!("{k}=")))
            .unwrap()
            .to_owned()
    };
    let (token, salt) = (param("t"), param("s"));
    assert_eq!(token, hex(&md5(format!("s3cret&pw{salt}").as_bytes())));
    assert_eq!(salt.len(), 16);
    c.search("again").unwrap();
    let again = fs::read_to_string(root.join("config")).unwrap();
    assert!(!again.contains(&salt), "a fresh salt per request");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn search_and_albums_read_navidromes_answers() {
    let root = dir("search");
    let c = client(
        &root,
        &ok(r#""searchResult3":{
            "album":[{"id":"al1","name":"Synthwave Demo Album","artist":"Test Artist 1",
                      "year":2024,"songCount":6,"duration":1543,"coverArt":"al-al1"}],
            "song":{"id":"s1","title":"Neon Grid","artist":"Test Artist 1",
                    "album":"Synthwave Demo Album","albumId":"al1","track":1,"duration":245,
                    "coverArt":"mf-s1"}}"#),
    );
    let found = c.search("synth").unwrap();
    assert_eq!(found.albums.len(), 1);
    let a = &found.albums[0];
    assert_eq!(
        (
            a.id.as_str(),
            a.title.as_str(),
            a.year,
            a.track_count,
            a.duration_ms
        ),
        ("al1", "Synthwave Demo Album", 2024, 6, 1_543_000)
    );
    assert_eq!(a.cover_id, "al-al1");
    assert_eq!(found.tracks.len(), 1, "a list of one may come as an object");
    assert_eq!(
        (found.tracks[0].number, found.tracks[0].duration_ms),
        (1, 245_000)
    );
    fake_curl(
        &root,
        &ok(r#""albumList2":{"album":[{"id":"a","name":"A"},{"id":"b","name":"B"}]}"#),
    );
    let all = c.search("  ").unwrap();
    assert_eq!(all.albums.len(), 2);
    let config = fs::read_to_string(root.join("config")).unwrap();
    assert!(config.contains("getAlbumList2?") && config.contains("type=alphabeticalByName"));
    fake_curl(
        &root,
        &ok(
            r#""album":{"id":"al1","song":[{"id":"s1","title":"One","track":1},
                                            {"id":"s2","title":"Two","track":2}]}"#,
        ),
    );
    let songs = c.album_tracks("al1").unwrap();
    assert_eq!(
        songs.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(),
        ["One", "Two"]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn server_errors_read_as_sentences() {
    let root = dir("errors");
    let c = client(
        &root,
        r#"{"subsonic-response":{"status":"failed","error":{"code":40,"message":"Wrong"}}}"#,
    );
    assert_eq!(
        c.search("x").unwrap_err(),
        "Wrong username or password in server.json"
    );
    fake_curl(&root, "<html>Router login</html>");
    assert!(c.search("x").unwrap_err().contains("Is the address right?"));
    fake_curl(&root, r#"{"something":"else"}"#);
    assert_eq!(
        c.search("x").unwrap_err(),
        "That address isn't a Subsonic server"
    );
    assert_eq!(curl_error(Some(7)), "Your server didn't answer.");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn songs_download_once_into_the_hidden_cache() {
    let root = dir("songs");
    let c = client(&root, "ID3 fake mp3 bytes");
    let path = c.song_file("tr/1?x").unwrap();
    assert!(path.starts_with(root.join("cache").join("songs")));
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("tr_1_x-") && name.ends_with(".mp3"),
        "{name}"
    );
    assert_eq!(fs::read(&path).unwrap(), b"ID3 fake mp3 bytes");
    let config = fs::read_to_string(root.join("config")).unwrap();
    assert!(config.contains("rest/download?") && config.contains("&id=tr%2F1%3Fx"));
    // Cached: the server is not asked again.
    fs::remove_file(root.join("config")).unwrap();
    assert_eq!(c.song_file("tr/1?x").unwrap(), path);
    assert!(!root.join("config").exists());
    // A Subsonic error in place of the file is not kept.
    fake_curl(
        &root,
        r#"{"subsonic-response":{"status":"failed","error":{"code":70,"message":"gone"}}}"#,
    );
    assert_eq!(
        c.song_file("other").unwrap_err(),
        "Your server doesn't have that any more"
    );
    let songs: Vec<_> = fs::read_dir(root.join("cache").join("songs"))
        .unwrap()
        .collect();
    assert_eq!(songs.len(), 1, "no part file left behind");
    fake_curl(&root, "fLaC....");
    assert!(c
        .song_file("lossless")
        .unwrap()
        .ends_with(format!("{}.flac", file_name("lossless"))));
    fake_curl(&root, "PNG");
    let cover = c.cover_file("al-1", 128).unwrap();
    assert!(cover.starts_with(root.join("cache").join("covers")));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_cache_drops_its_oldest_songs_past_its_limit() {
    let root = dir("trim");
    let now = std::time::SystemTime::now();
    for (i, name) in ["old", "mid", "new"].iter().enumerate() {
        let path = root.join(name);
        fs::write(&path, vec![0u8; 100]).unwrap();
        let age = std::time::Duration::from_secs(300 - 100 * i as u64);
        let f = fs::OpenOptions::new().write(true).open(&path).unwrap();
        f.set_modified(now - age).unwrap();
    }
    trim_cache(&root, 200, &root.join("old"));
    assert!(root.join("old").exists(), "the song being played is kept");
    assert!(!root.join("mid").exists());
    assert!(root.join("new").exists());
    fs::remove_dir_all(root).unwrap();
}
