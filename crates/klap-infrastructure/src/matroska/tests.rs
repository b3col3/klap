use std::{cell::Cell, collections::BTreeSet, path::PathBuf};

use klap_domain::TrackKind;

use super::{
    ebml::{children, long_size, put, put_id, put_uint},
    *,
};

fn element(id: u32, build: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let (mut data, mut out) = (Vec::new(), Vec::new());
    build(&mut data);
    put(&mut out, id, &data);
    out
}

fn track(number: u64, kind: u64, codec: &str, language: &str, default: Option<u64>) -> Vec<u8> {
    element(id::TRACK, |t| {
        put(t, id::CRC, &[1, 2, 3, 4]);
        put_uint(t, id::TRACK_NUMBER, number);
        put_uint(t, id::TRACK_UID, number + 1000);
        put_uint(t, id::TRACK_TYPE, kind);
        put(t, id::CODEC, codec.as_bytes());
        put(t, id::LANGUAGE, language.as_bytes());
        if let Some(default) = default {
            put_uint(t, id::FLAG_DEFAULT, default);
        }
    })
}

fn block(track: u8, content: &str) -> Vec<u8> {
    let mut data = vec![0x80 | track, 0, 0, 0x80];
    data.extend_from_slice(content.as_bytes());
    data
}

/// Image 1, audio 2 (jpn) et 3 (fre), sous-titres 4 (fre).
fn sample(cues_first: bool) -> Vec<u8> {
    let mut file = element(id::EBML, |e| put(e, 0x4282, b"matroska"));
    let clusters: Vec<Vec<u8>> = (0..3_u64)
        .map(|n| {
            element(id::CLUSTER, |c| {
                put(c, id::CRC, &[9, 9, 9, 9]);
                put_uint(c, id::TIMESTAMP, n * 1000);
                put_uint(c, id::POSITION, 77);
                // Le dernier ne contient que de l'audio retiré.
                if n < 2 {
                    put(c, id::SIMPLE_BLOCK, &block(1, &format!("image{n}")));
                    put(c, id::SIMPLE_BLOCK, &block(2, &format!("jpn{n}")));
                }
                put(c, id::SIMPLE_BLOCK, &block(3, &format!("fre{n}")));
                if n < 2 {
                    let group = element(id::BLOCK_GROUP, |g| {
                        put(g, id::BLOCK, &block(4, &format!("texte{n}")));
                        put_uint(g, 0x9B, 500);
                    });
                    c.extend_from_slice(&group);
                }
            })
        })
        .collect();
    let info = element(id::INFO, |i| put_uint(i, 0x2A_D7B1, 1_000_000));
    let tracks = element(id::TRACKS, |t| {
        t.extend_from_slice(&track(1, 1, "V_AV1", "und", None));
        t.extend_from_slice(&track(2, 2, "A_OPUS", "jpn", None));
        t.extend_from_slice(&track(3, 2, "A_AAC", "fre", Some(0)));
        t.extend_from_slice(&track(4, 17, "S_TEXT/ASS", "fre", Some(1)));
    });
    let tags = element(id::TAGS, |t| {
        for (uids, name) in [(vec![1003], "seul"), (vec![1002, 1003], "deux")] {
            let tag = element(id::TAG, |t| {
                let targets = element(id::TARGETS, |t| {
                    for uid in uids {
                        put_uint(t, id::TAG_TRACK_UID, uid);
                    }
                });
                t.extend_from_slice(&targets);
                put(t, 0x67C8, name.as_bytes());
            });
            t.extend_from_slice(&tag);
        }
    });
    let fonts = element(id::ATTACHMENTS, |a| put(a, 0x61A7, b"police"));

    let cues = |start: u64| {
        element(id::CUES, |c| {
            let mut position = start;
            for (n, cluster) in clusters.iter().enumerate() {
                let point = element(id::CUE_POINT, |p| {
                    put_uint(p, id::CUE_TIME, n as u64 * 1000);
                    for number in [1, 3] {
                        let place = element(id::CUE_TRACK_POSITIONS, |t| {
                            put_uint(t, id::CUE_TRACK, number);
                            // Largeur fixe : l'index peut précéder les images.
                            put(t, id::CUE_CLUSTER_POSITION, &position.to_be_bytes());
                            // Contrôle, horodatage et position précèdent l'image.
                            put_uint(t, id::CUE_RELATIVE_POSITION, if n == 0 { 12 } else { 13 });
                        });
                        p.extend_from_slice(&place);
                    }
                });
                c.extend_from_slice(&point);
                position += cluster.len() as u64;
            }
        })
    };
    let mut content = Vec::new();
    put(&mut content, id::VOID, &[0; 30]);
    for part in [&info, &tracks, &fonts] {
        content.extend_from_slice(part);
    }
    let start = content.len() as u64;
    if cues_first {
        content.extend_from_slice(&cues(start + cues(0).len() as u64));
    }
    clusters.iter().for_each(|c| content.extend_from_slice(c));
    if !cues_first {
        content.extend_from_slice(&cues(start));
    }
    content.extend_from_slice(&tags);
    put_id(&mut file, id::SEGMENT);
    file.extend_from_slice(&long_size(content.len() as u64));
    file.extend_from_slice(&content);
    file
}

struct World {
    dir: tempfile::TempDir,
    source: PathBuf,
    output: PathBuf,
}

fn world(content: &[u8]) -> World {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("a.mkv");
    fs::write(&source, content).unwrap();
    World {
        output: dir.path().join("a.partial"),
        source,
        dir,
    }
}

fn edit(remove: &[u64], launch: &[(u64, bool)]) -> TrackEdit {
    TrackEdit {
        remove: remove.iter().copied().collect::<BTreeSet<_>>(),
        launch: launch.iter().copied().collect(),
    }
}

fn contains(data: &[u8], text: &str) -> bool {
    data.windows(text.len()).any(|w| w == text.as_bytes())
}

#[test]
fn lists_tracks() {
    let w = world(&sample(false));
    let tracks = Matroska.read(&w.source).unwrap().unwrap();
    let found: Vec<_> = tracks
        .iter()
        .map(|t| {
            (
                t.number,
                t.kind,
                t.codec.as_str(),
                t.language.code(),
                t.default,
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (2, TrackKind::Audio, "Opus", "ja", true),
            (3, TrackKind::Audio, "AAC", "fr", false),
            (4, TrackKind::Subtitle, "ASS", "fr", true)
        ]
    );
    let other = world(b"RIFF....AVI ");
    assert_eq!(Matroska.read(&other.source).unwrap(), None);
    assert_eq!(Matroska.read(&world(b"").source).unwrap(), None);
}

#[test]
fn removes_a_track_and_keeps_the_others_intact() {
    for cues_first in [false, true] {
        let original = sample(cues_first);
        let w = world(&original);
        Matroska
            .write(&w.source, &w.output, &edit(&[3], &[(4, false)]), &|_| true)
            .unwrap();
        assert_eq!(fs::read(&w.source).unwrap(), original);

        let copy = fs::read(&w.output).unwrap();
        for text in [
            "image0", "image1", "jpn0", "jpn1", "texte1", "police", "deux",
        ] {
            assert!(contains(&copy, text), "{text}");
        }
        for text in ["fre0", "fre2", "seul"] {
            assert!(!contains(&copy, text), "{text}");
        }
        let tracks = Matroska.read(&w.output).unwrap().unwrap();
        let left: Vec<_> = tracks.iter().map(|t| (t.number, t.default)).collect();
        assert_eq!(left, [(2, true), (4, false)]);

        // L'index mène à un bloc de la bonne piste.
        let top = children(&copy).nth(1).unwrap().unwrap();
        let cues = children(top.data).map(Result::unwrap);
        let cues = cues.into_iter().find(|e| e.id == id::CUES).unwrap();
        let points: Vec<_> = children(cues.data).map(Result::unwrap).collect();
        assert_eq!(points.len(), 2);
        for (n, point) in points.iter().enumerate() {
            let place = children(point.data).nth(1).unwrap().unwrap();
            let values: Vec<_> = children(place.data)
                .map(|e| e.unwrap().uint().unwrap())
                .collect();
            let cluster = &top.data[usize::try_from(values[1]).unwrap()..];
            let cluster = children(cluster).next().unwrap().unwrap();
            let at = &cluster.data[usize::try_from(values[2]).unwrap()..];
            let block = children(at).next().unwrap().unwrap();
            assert!(contains(block.data, &format!("image{n}")));
        }
        assert_eq!(fs::read_dir(w.dir.path()).unwrap().count(), 2);
    }
}

#[test]
fn refuses_unusual_files() {
    let good = sample(false);
    let segment = 4 + 1 + 11;
    let mut live = good.clone();
    live[segment + 4..segment + 12].copy_from_slice(&[0x01, 255, 255, 255, 255, 255, 255, 255]);
    let mut garbage = good.clone();
    garbage.extend_from_slice(b"reste");
    let cut = good[..good.len() - 40].to_vec();
    for (name, content) in [("cut", cut), ("garbage", garbage)] {
        let w = world(&content);
        let result = Matroska.write(&w.source, &w.output, &edit(&[3], &[]), &|_| true);
        assert!(result.is_err(), "{name}");
        assert!(!w.output.exists(), "{name}");
        assert_eq!(fs::read(&w.source).unwrap(), content);
    }
    // Taille totale inconnue, mais contenu régulier : lisible sans risque.
    let w = world(&live);
    let result = Matroska.write(&w.source, &w.output, &edit(&[3], &[]), &|_| true);
    assert_eq!(result, Ok(()));
    // La piste demandée n'existe plus dans le fichier.
    let w = world(&good);
    let result = Matroska.write(&w.source, &w.output, &edit(&[8], &[]), &|_| true);
    assert!(result.is_err() && !w.output.exists());
}

#[test]
fn stops_at_any_time_without_leftovers() {
    let w = world(&sample(false));
    for limit in 0..5 {
        let calls = Cell::new(0);
        let result = Matroska.write(&w.source, &w.output, &edit(&[3], &[]), &|part| {
            assert!((0.0..=1.0).contains(&part));
            calls.set(calls.get() + 1);
            calls.get() <= limit
        });
        assert!(result.is_err(), "{limit}");
        assert!(!w.output.exists());
    }
}
