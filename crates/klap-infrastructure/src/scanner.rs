use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use klap_application::{MediaScanner, PortError};
use klap_domain::MediaFile;
use walkdir::{DirEntry, WalkDir};

const VIDEO: [&str; 17] = [
    "mkv", "mp4", "avi", "m4v", "mov", "wmv", "ts", "m2ts", "mts", "webm", "mpg", "mpeg", "flv",
    "ogm", "ogv", "divx", "vob",
];
const COMPANION: [&str; 9] = [
    "srt", "ass", "ssa", "sub", "idx", "sup", "vtt", "smi", "nfo",
];

#[derive(Debug, Default)]
pub struct DiskScanner;

fn has_extension(path: &Path, known: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| known.iter().any(|k| k.eq_ignore_ascii_case(e)))
}

fn is_hidden(entry: &DirEntry) -> bool {
    entry.depth() > 0 && entry.file_name().to_string_lossy().starts_with('.')
}

fn is_sample(path: &Path) -> bool {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    stem == "sample" || stem.ends_with("-sample") || stem.ends_with(".sample")
}

impl MediaScanner for DiskScanner {
    fn scan(&self, root: &Path, subfolders: bool) -> Result<Vec<MediaFile>, PortError> {
        std::fs::read_dir(root).map_err(PortError::new)?;

        let mut videos: Vec<MediaFile> = Vec::new();
        let mut companions: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
        let entries = WalkDir::new(root)
            .max_depth(if subfolders { usize::MAX } else { 1 })
            .follow_links(false)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|e| !is_hidden(e));
        for entry in entries {
            // Un sous-dossier illisible n'empêche pas de lister le reste.
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    tracing::warn!(%error, "unreadable entry skipped");
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if has_extension(path, &VIDEO) && !is_sample(path) {
                videos.push(MediaFile {
                    path: path.to_path_buf(),
                    size: entry.metadata().map_or(0, |m| m.len()),
                    companions: vec![],
                });
            } else if has_extension(path, &COMPANION)
                && let Some(parent) = path.parent()
            {
                companions
                    .entry(parent.to_path_buf())
                    .or_default()
                    .push(path.to_path_buf());
            }
        }
        attach(&mut videos, &companions);
        Ok(videos)
    }
}

/// Rattache chaque fichier associé à la vidéo dont le nom est le plus long
/// préfixe : `Film.2.fr.srt` va à `Film.2.mkv`, pas à `Film.mkv`.
fn attach(videos: &mut [MediaFile], companions: &HashMap<PathBuf, Vec<PathBuf>>) {
    let mut by_dir: HashMap<PathBuf, Vec<(String, usize)>> = HashMap::new();
    for (index, video) in videos.iter().enumerate() {
        if let (Some(dir), Some(stem)) = (
            video.path.parent(),
            video.path.file_stem().and_then(|s| s.to_str()),
        ) {
            by_dir
                .entry(dir.to_path_buf())
                .or_default()
                .push((format!("{stem}."), index));
        }
    }
    for (dir, files) in companions {
        let Some(stems) = by_dir.get(dir) else {
            continue;
        };
        for file in files {
            let Some(name) = file.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let owner = stems
                .iter()
                .filter(|(stem, _)| name.starts_with(stem))
                .max_by_key(|(stem, _)| stem.len());
            if let Some((_, index)) = owner {
                videos[*index].companions.push(file.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn finds_videos_and_their_companions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("s/.trash")).unwrap();
        for name in [
            "Film.mkv",
            "Film.fr.srt",
            "Film.2.MP4",
            "Film.2.en.srt",
            "Film.2.nfo",
            "autre.srt",
            "sample.mkv",
            "image.jpg",
            "s/ep.avi",
            "s/.trash/x.mkv",
        ] {
            fs::write(root.join(name), "x").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("Film.mkv"), root.join("lien.mkv")).unwrap();

        let names = |subfolders| -> Vec<_> {
            let found = DiskScanner.scan(root, subfolders).unwrap();
            found
                .iter()
                .map(|f| (f.file_name(), f.companions.len()))
                .collect()
        };
        let direct = [("Film.2.MP4".to_owned(), 2), ("Film.mkv".to_owned(), 1)];
        assert_eq!(names(false), direct);
        assert_eq!(
            names(true),
            [&direct[..], &[("ep.avi".to_owned(), 0)]].concat()
        );
        assert!(DiskScanner.scan(&root.join("absent"), true).is_err());
    }
}
