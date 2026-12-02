use std::time::Duration;
use media_remote::NowPlayingPerl;
use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};
use catbox::*;
use std::io::Cursor;
use image::ImageFormat;
use std::hash::{Hash, Hasher};
use std::collections::hash_map::DefaultHasher;

#[derive(PartialEq, Clone)]
struct MediaState {
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    bundle_id: Option<String>,
    is_playing: Option<bool>,
}

#[tokio::main]
async fn main() {
    let mut client = DiscordIpcClient::new("1576854065940533332");
    client.connect().unwrap();
    println!("Connected to Discord!");

    let np = NowPlayingPerl::new();
    let mut p_state: Option<MediaState> = None;
    let mut previous_elapsed: Option<f64> = None;
    let mut resume_grace = 0;
    let mut previous_art_hash: Option<u64> = None;
    let mut previous_art_url: Option<String> = None;

    loop {
        let guard = np.get_info();

        if let Some(info) = guard.as_ref() {
            if info.bundle_id.as_deref() == Some("com.zarz.mornye") {
                let c_state: MediaState = MediaState {
                    title: info.title.clone(),
                    artist: info.artist.clone(),
                    album: info.album.clone(),
                    bundle_id: info.bundle_id.clone(),
                    is_playing: info.is_playing,
                };
                println!("Playing: {:?}, Elapsed: {:?}", info.is_playing, info.elapsed_time);
                let playback_changed = p_state.as_ref().and_then(|state| state.is_playing) != c_state.is_playing;
                if playback_changed && c_state.is_playing == Some(true) {
                    resume_grace = 2;
                }
                let elapsed_time = info.elapsed_time;
                let mut repeat_detected = false;
                let mut seek_detected = false;
                if let Some(duration) = info.duration {
                    if let Some(previous) = previous_elapsed {
                        if let Some(current) = elapsed_time {
                            if previous > duration * 0.95 && current < 3.0 {
                                repeat_detected = true;
                                println!("Repeat detected!");
                                } else if c_state.is_playing == Some(true)
                                    && p_state.as_ref().and_then(|state| state.is_playing) == Some(true)
                                    && resume_grace == 0
                                    && (current - previous).abs() > 3.0
                                {
                                seek_detected = true;
                                println!("Seek detected!"); 
                            }
                        }
                    }
                }
                if resume_grace > 0 {
                    resume_grace -= 1;
                }
                previous_elapsed = elapsed_time;
                let mut start_timestamp = None;
                let mut end_timestamp = None;

                let metadata_changed = p_state.as_ref() != Some(&c_state);

                if metadata_changed {
                    println!("Playback changed!");

                    match &c_state.title {
                        Some(title) => println!("Title: {}", title),
                        None => println!("Title unavailable."),
                    }

                    match &c_state.artist {
                        Some(artist) => println!("Artist: {}", artist),
                        None => println!("Artist unavailable."),
                    }

                    match &c_state.bundle_id {
                        Some(bundle_id) => println!("Bundle ID: {}", bundle_id),
                        None => println!("Bundle ID unavailable."),
                    }

                    p_state = Some(c_state.clone());
                };

                let mut artwork_changed = false;

                match &info.album_cover {
                    Some(album_cover) => {
                        let mut hasher = DefaultHasher::new();
                        let mut buffer = Cursor::new(Vec::new());

                        album_cover
                            .write_to(&mut buffer, ImageFormat::Png)
                            .unwrap();

                        let image_bytes = buffer.into_inner();
                        image_bytes.hash(&mut hasher);
                        let hash = hasher.finish();

                        artwork_changed = previous_art_hash != Some(hash);

                        if artwork_changed {
                            println!("Album artwork changed!");

                            match std::fs::write("artwork.png", &image_bytes) {
                                Ok(()) => {
                                    match catbox::file::from_file("artwork.png", None).await {
                                        Ok(url) => {
                                            println!("Uploaded artwork: {}", url);
                                            previous_art_url = Some(url);
                                            previous_art_hash = Some(hash);
                                        }
                                        Err(error) => {
                                            println!("Artwork upload failed: {}", error);
                                        }
                                    }
                                }
                                Err(error) => {
                                    println!("Could not save artwork: {}", error);
                                }
                            }
                        }
                    }
                    None => println!("Album artwork unavailable."),
                }

                if metadata_changed || artwork_changed || playback_changed || repeat_detected || seek_detected {
                    if c_state.bundle_id.as_deref() == Some("com.zarz.mornye") {
                        println!(
                            "Sending image URL: {}",
                            previous_art_url.as_deref().unwrap_or("NONE")
                        );

                        println!("RPC artwork URL: {:?}", previous_art_url);
                        println!("About to get fresh info");
                        drop(guard);
                        let fresh_info = np.get_info();
                        println!("Got fresh info");
                        if let Some(fresh_info) = fresh_info.as_ref() {
                            if let Some(elapsed) = fresh_info.elapsed_time {
                                if let Some(duration) = fresh_info.duration {
                                    let c_time = std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .unwrap()
                                        .as_millis();

                                    let elapsed_ms = (elapsed * 1000.0) as u128;
                                    let duration_ms = (duration * 1000.0) as u128;

                                    start_timestamp = Some((c_time - elapsed_ms) as i64);
                                    end_timestamp =
                                        Some(start_timestamp.unwrap() + duration_ms as i64);
                                }
                            }
                        }
                        let mut activity = activity::Activity::new()
                            .activity_type(activity::ActivityType::Listening)
                            .name("Mornye")
                            .details(
                                c_state.title.as_deref().unwrap_or("Unknown title")
                            )
                            .state(
                                c_state.artist.as_deref().unwrap_or("Unknown artist")
                            )
                            .assets(
                                activity::Assets::new()
                                    .large_image(
                                        previous_art_url.as_deref().unwrap_or("")
                                    )
                            );
                            activity = activity.timestamps(
                                activity::Timestamps::new()
                                    .start(start_timestamp.unwrap())
                                    .end(end_timestamp.unwrap())
                            );
                        if c_state.is_playing == Some(true) {
                            client.set_activity(activity).unwrap();
                        } else {
                            client.clear_activity().unwrap();
                        }
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
            }
        } else {
            if p_state.is_some() {
                println!("Playback information disappeared!");
                p_state = None;
            }
        }
    }
}
