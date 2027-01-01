use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use thiserror::Error;

use crate::{MediaFile, media::file_name};

/// Fichier à renommer et destination voulue pour la vidéo.
#[derive(Debug, Clone)]
pub struct PlanRequest {
    pub file: MediaFile,
    pub destination: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Blocker {
    #[error("another file would get the same name: {}", .0.display())]
    Duplicate(PathBuf),
    #[error("a file already exists: {}", .0.display())]
    AlreadyExists(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanStatus {
    Ready,
    Unchanged,
    Blocked(Blocker),
}

#[derive(Debug, Clone)]
pub struct PlanItem {
    pub source: PathBuf,
    pub destination: PathBuf,
    /// La vidéo d'abord, puis ses fichiers associés.
    pub moves: Vec<Move>,
    pub status: PlanStatus,
}

#[derive(Debug, Clone, Default)]
pub struct RenamePlan {
    pub items: Vec<PlanItem>,
}

impl RenamePlan {
    /// `occupied(destination, source)` indique si la destination existe déjà et
    /// désigne un autre fichier que la source.
    pub fn build(requests: Vec<PlanRequest>, occupied: impl Fn(&Path, &Path) -> bool) -> Self {
        let mut items: Vec<PlanItem> = requests.into_iter().map(PlanItem::new).collect();
        block_duplicates(&mut items);

        let occupied: Vec<Vec<bool>> = items
            .iter()
            .map(|item| {
                item.moves
                    .iter()
                    .map(|m| occupied(&m.to, &m.from))
                    .collect()
            })
            .collect();

        // Une destination occupée reste valable si son occupant part aussi.
        // Bloquer un élément peut en bloquer d'autres : on répète jusqu'à stabilité.
        loop {
            let leaving: HashSet<PathBuf> = items
                .iter()
                .filter(|i| i.status == PlanStatus::Ready)
                .flat_map(|i| i.moves.iter().map(|m| m.from.clone()))
                .collect();
            let mut changed = false;
            for (item, occupied) in items.iter_mut().zip(&occupied) {
                if item.status != PlanStatus::Ready {
                    continue;
                }
                let obstacle = item
                    .moves
                    .iter()
                    .zip(occupied)
                    .find(|(m, occupied)| **occupied && !leaving.contains(&m.to));
                if let Some((m, _)) = obstacle {
                    item.status = PlanStatus::Blocked(Blocker::AlreadyExists(m.to.clone()));
                    changed = true;
                }
            }
            if !changed {
                return Self { items };
            }
        }
    }

    /// Plan qui refait des déplacements déjà connus. Une vidéo et les fichiers
    /// qui la suivent restent ensemble : ils bougent tous ou pas du tout.
    pub fn from_moves(moves: &[Move], occupied: impl Fn(&Path, &Path) -> bool) -> Self {
        let mut requests: Vec<PlanRequest> = Vec::new();
        for m in moves {
            let leader = requests.iter_mut().find(|r| {
                r.file.path.parent() == m.from.parent()
                    && companion_destination(&r.file.path, &m.from, &r.destination).as_ref()
                        == Some(&m.to)
            });
            match leader {
                Some(request) => request.file.companions.push(m.from.clone()),
                None => requests.push(PlanRequest {
                    file: MediaFile {
                        path: m.from.clone(),
                        size: 0,
                        companions: vec![],
                    },
                    destination: m.to.clone(),
                }),
            }
        }
        Self::build(requests, occupied)
    }

    pub fn ready(&self) -> impl Iterator<Item = &PlanItem> {
        self.items.iter().filter(|i| i.status == PlanStatus::Ready)
    }
}

impl PlanItem {
    fn new(request: PlanRequest) -> Self {
        let PlanRequest { file, destination } = request;
        let mut moves = vec![Move {
            from: file.path.clone(),
            to: destination.clone(),
        }];
        moves.extend(file.companions.iter().filter_map(|companion| {
            Some(Move {
                from: companion.clone(),
                to: companion_destination(&file.path, companion, &destination)?,
            })
        }));
        moves.retain(|m| m.from != m.to);
        let status = if moves.is_empty() {
            PlanStatus::Unchanged
        } else {
            PlanStatus::Ready
        };
        Self {
            source: file.path,
            destination,
            moves,
            status,
        }
    }
}

/// `Film.fr.srt` devient `Nouveau nom.fr.srt`.
fn companion_destination(video: &Path, companion: &Path, destination: &Path) -> Option<PathBuf> {
    let video_stem = video.file_stem()?.to_str()?;
    let name = companion.file_name()?.to_str()?;
    let suffix = name.strip_prefix(video_stem)?;
    let new_stem = destination.file_stem()?.to_str()?;
    Some(destination.with_file_name(format!("{new_stem}{suffix}")))
}

/// Compare sans tenir compte de la casse : Windows et macOS ne la distinguent pas.
fn block_duplicates(items: &mut [PlanItem]) {
    let key = |p: &Path| p.to_string_lossy().to_lowercase();
    let mut count: HashMap<String, usize> = HashMap::new();
    for item in items.iter() {
        // Un fichier déjà bien nommé occupe sa place.
        if item.status == PlanStatus::Unchanged {
            *count.entry(key(&item.destination)).or_default() += 1;
        }
        for m in &item.moves {
            *count.entry(key(&m.to)).or_default() += 1;
        }
    }
    for item in items.iter_mut() {
        let duplicate = item.moves.iter().find(|m| count[&key(&m.to)] > 1);
        if let Some(m) = duplicate {
            item.status = PlanStatus::Blocked(Blocker::Duplicate(m.to.clone()));
        }
    }
}

/// Chemin final d'une vidéo. Sans `root`, le fichier reste dans son dossier et
/// seul le dernier élément de `components` est utilisé.
pub fn destination_for(
    source: &Path,
    components: &[String],
    root: Option<&Path>,
) -> Option<PathBuf> {
    let (stem, folders) = components.split_last()?;
    let name = match source.extension() {
        Some(ext) => format!("{stem}.{}", ext.to_string_lossy()),
        None => stem.clone(),
    };
    let mut path = match root {
        Some(root) => folders.iter().fold(root.to_path_buf(), |p, f| p.join(f)),
        None => source.parent()?.to_path_buf(),
    };
    path.push(name);
    debug_assert!(!file_name(&path).is_empty());
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(from: &str, companions: &[&str], to: &str) -> PlanRequest {
        PlanRequest {
            file: MediaFile {
                path: from.into(),
                size: 1,
                companions: companions.iter().map(PathBuf::from).collect(),
            },
            destination: to.into(),
        }
    }

    fn plan(requests: Vec<PlanRequest>, existing: &[&str]) -> Vec<PlanStatus> {
        let existing: Vec<PathBuf> = existing.iter().map(PathBuf::from).collect();
        RenamePlan::build(requests, |to, from| {
            to != from && existing.iter().any(|e| e == to)
        })
        .items
        .into_iter()
        .map(|i| i.status)
        .collect()
    }

    #[test]
    fn computes_destinations() {
        let parts = ["Dark".to_owned(), "Dark S01E01.v2".to_owned()];
        let source = Path::new("/dl/x.MKV");
        assert_eq!(
            destination_for(source, &parts, Some(Path::new("/tv"))).unwrap(),
            Path::new("/tv/Dark/Dark S01E01.v2.MKV")
        );
        assert_eq!(
            destination_for(source, &parts, None).unwrap(),
            Path::new("/dl/Dark S01E01.v2.MKV")
        );
    }

    #[test]
    fn companions_follow_the_video() {
        let plan = RenamePlan::build(
            vec![request(
                "/a/x.mkv",
                &["/a/x.fr.srt", "/a/x.nfo"],
                "/b/Film (1.5).mkv",
            )],
            |_, _| false,
        );
        let targets: Vec<_> = plan.items[0].moves.iter().map(|m| m.to.clone()).collect();
        assert_eq!(
            targets,
            [
                "/b/Film (1.5).mkv",
                "/b/Film (1.5).fr.srt",
                "/b/Film (1.5).nfo"
            ]
            .map(PathBuf::from)
        );
    }

    #[test]
    fn detects_conflicts() {
        let duplicate = plan(
            vec![request("/a/1", &[], "/a/X"), request("/a/2", &[], "/a/x")],
            &["/a/1", "/a/2"],
        );
        assert!(
            duplicate
                .iter()
                .all(|s| matches!(s, PlanStatus::Blocked(Blocker::Duplicate(_))))
        );

        let exists = plan(vec![request("/a/1", &[], "/a/2")], &["/a/1", "/a/2"]);
        assert_eq!(
            exists,
            [PlanStatus::Blocked(Blocker::AlreadyExists("/a/2".into()))]
        );
        assert_eq!(
            plan(vec![request("/a/1", &[], "/a/1")], &["/a/1"]),
            [PlanStatus::Unchanged]
        );
    }

    #[test]
    fn allows_swaps_and_cascades_blocks() {
        let swap = || vec![request("/a/1", &[], "/a/2"), request("/a/2", &[], "/a/1")];
        assert_eq!(
            plan(swap(), &["/a/1", "/a/2"]),
            [PlanStatus::Ready, PlanStatus::Ready]
        );
        // 2 -> 3 est bloqué, donc 1 -> 2 l'est aussi.
        let chain = vec![request("/a/1", &[], "/a/2"), request("/a/2", &[], "/a/3")];
        assert!(
            plan(chain, &["/a/1", "/a/2", "/a/3"])
                .iter()
                .all(|s| matches!(s, PlanStatus::Blocked(Blocker::AlreadyExists(_))))
        );
    }
}
