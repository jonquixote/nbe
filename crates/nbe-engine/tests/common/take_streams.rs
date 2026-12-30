//! What a take's file holds (v0.4.46 row 91): one picture, the whole show's
//! sound, and a track for each part of it. One copy, included by each test
//! binary that reads a take with `ffprobe -show_streams`.

/// `guests`: the names of the guests' tracks, the last of them those who come
/// later.
pub fn assert_streams(read: &serde_json::Value, guests: &[&str], what: &str) {
    let streams = read["streams"].as_array().expect("streams array");
    let of = |kind: &str| -> Vec<&serde_json::Value> {
        let all = streams.iter();
        all.filter(|s| s["codec_type"] == kind).collect()
    };
    let (pictures, sounds) = (of("video"), of("audio"));
    assert_eq!(pictures.len(), 1, "{what}: one picture");
    assert_eq!(pictures[0]["codec_name"], "h264", "{what}");
    assert_eq!(
        streams.len(),
        1 + sounds.len(),
        "{what}: and sound, nothing else"
    );
    assert!(sounds.iter().all(|s| s["codec_name"] == "aac"), "{what}");
    let titles: Vec<_> = sounds
        .iter()
        .map(|s| s["tags"]["handler_name"].as_str().unwrap_or("none"))
        .collect();
    let mut want = vec![
        "The whole show",
        "Microphone",
        "Videos and pages",
        "Music",
        "Sounds",
    ];
    want.extend(guests);
    assert_eq!(titles, want, "{what}");
    let on: Vec<_> = sounds
        .iter()
        .map(|s| s["disposition"]["default"] == 1)
        .collect();
    assert!(
        on[0] && !on[1..].contains(&true),
        "{what}: a player plays the whole, {on:?}"
    );
}
