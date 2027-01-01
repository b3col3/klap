//! Parcours complet sur de vrais fichiers : scan, plan, renommage, annulation.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use klap_application::{
    ApplyRenamePlan, ApplyReport, BuildRenamePlan, JournalEvent, PreviewInput, RedoRename,
    RenameJournal, ScanLibrary, ScannedFile, Settings, UndoRename, history,
};
use klap_domain::{
    Episode, Identification, MediaKind, MediaMatch, PlanStatus, ProviderId, RenamePlan,
};
use klap_infrastructure::{DiskMover, DiskScanner, FileJournal, HunchParser};
use tempfile::TempDir;

struct World {
    dir: TempDir,
    journal: Arc<FileJournal>,
}

impl World {
    fn new(files: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for name in files {
            let path = dir.path().join("lib").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, name).unwrap();
        }
        let journal = Arc::new(FileJournal::new(dir.path().join("journal.jsonl")));
        Self { dir, journal }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("lib")
    }

    /// Chemin relatif -> contenu ; le contenu est le nom d'origine.
    fn tree(&self) -> BTreeMap<String, String> {
        fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let name = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace('\\', "/");
                if path.is_dir() {
                    out.insert(format!("{name}/"), String::new());
                    walk(&path, root, out);
                } else {
                    out.insert(name, fs::read_to_string(&path).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.root(), &self.root(), &mut out);
        out
    }

    fn scan(&self) -> Vec<ScannedFile> {
        ScanLibrary::new(Arc::new(DiskScanner), Arc::new(HunchParser))
            .run(&self.root(), true)
            .unwrap()
    }

    fn plan(
        &self,
        settings: &Settings,
        identify: impl Fn(&ScannedFile) -> Identification,
    ) -> RenamePlan {
        let files: Vec<_> = self.scan().into_iter().map(|f| (identify(&f), f)).collect();
        let inputs = files.iter().map(|(identification, f)| PreviewInput {
            file: &f.file,
            release: &f.parsed.release,
            identification,
        });
        let preview = BuildRenamePlan::new(Arc::new(DiskMover)).run(inputs, &self.root(), settings);
        assert_eq!(preview.issues, []);
        preview.plan
    }

    fn apply(&self, plan: &RenamePlan) -> ApplyReport {
        ApplyRenamePlan::new(Arc::new(DiskMover), self.journal.clone())
            .run(plan)
            .unwrap()
    }

    fn undo(&self) -> usize {
        // Nouvelle instance du journal : comme après un redémarrage.
        let journal = Arc::new(FileJournal::new(self.dir.path().join("journal.jsonl")));
        let report = UndoRename::new(Arc::new(DiskMover), journal).run().unwrap();
        let report = report.expect("a batch to undo");
        assert_eq!(report.failures, []);
        report.restored
    }

    /// Refait le dernier lot annulé.
    fn redo(&self) -> Option<ApplyReport> {
        let batches = history(self.journal.read().unwrap());
        let batch = batches.iter().rfind(|b| b.can_redo())?.id;
        let redo = RedoRename::new(Arc::new(DiskMover), self.journal.clone());
        Some(redo.run(batch).unwrap().expect("a batch to redo"))
    }
}

fn identified(file: &ScannedFile, title: &str) -> Identification {
    let kind = file.parsed.kind;
    Identification {
        media: MediaMatch {
            provider: ProviderId::Tmdb,
            id: "1".into(),
            kind,
            title: title.into(),
            original_title: None,
            aliases: vec![],
            year: file.parsed.year,
            overview: None,
            poster_url: None,
            links: klap_domain::Links::default(),
        },
        kind,
        episodes: file
            .parsed
            .episodes
            .iter()
            .map(|&number| Episode {
                season: file.parsed.season.unwrap_or(1),
                number,
                absolute: None,
                title: Some(format!("Titre {number}")),
                id: None,
                aired: None,
            })
            .collect(),
    }
}

const FILES: [&str; 4] = [
    "The.Matrix.1999.1080p.mkv",
    "The.Matrix.1999.1080p.fr.srt",
    "dl/dark.s01e02.mkv",
    "notes.txt",
];

#[test]
fn organizes_then_restores_the_exact_original_tree() {
    let world = World::new(&FILES);
    let before = world.tree();
    let plan = world.plan(&Settings::default(), |f| identified(f, &f.parsed.title));
    assert_eq!(world.tree(), before, "a preview must not touch the disk");

    let report = world.apply(&plan);
    assert_eq!((report.renamed.len(), report.failures.len()), (2, 0));
    let after = world.tree();
    assert_eq!(after["Films/The Matrix (1999).mkv"], FILES[0]);
    assert_eq!(after["Films/The Matrix (1999).fr.srt"], FILES[1]);
    let episode = after.iter().find(|(name, _)| {
        name.to_lowercase()
            .ends_with("saison 01/dark - s01-e02 - titre 2.mkv")
    });
    assert_eq!(episode.unwrap().1, FILES[2]);

    assert_eq!(world.undo(), 3);
    assert_eq!(world.tree(), before);
    let undo = UndoRename::new(Arc::new(DiskMover), world.journal.clone());
    assert!(undo.run().unwrap().is_none());

    // Refaire, puis annuler de nouveau.
    let report = world.redo().unwrap();
    assert_eq!((report.moves.len(), report.failures.len()), (3, 0));
    assert_eq!(world.tree(), after);
    assert!(world.redo().is_none(), "only once");
    assert_eq!(world.undo(), 3);
    assert_eq!(world.tree(), before);
}

#[test]
fn redoing_never_overwrites_and_can_be_finished_later() {
    let world = World::new(&FILES);
    let plan = world.plan(&Settings::default(), |f| identified(f, &f.parsed.title));
    world.apply(&plan);
    let after = world.tree();
    world.undo();

    // Le nom du sous-titre est pris : le film l'attend, l'épisode avance.
    let taken = world.root().join("Films/The Matrix (1999).fr.srt");
    fs::create_dir_all(taken.parent().unwrap()).unwrap();
    fs::write(&taken, "intrus").unwrap();
    let report = world.redo().unwrap();
    assert_eq!((report.moves.len(), report.failures.len()), (1, 1));
    assert_eq!(fs::read_to_string(&taken).unwrap(), "intrus");
    assert!(world.root().join(FILES[0]).exists() && world.root().join(FILES[1]).exists());

    fs::remove_file(&taken).unwrap();
    assert_eq!(world.redo().unwrap().failures, []);
    assert_eq!(world.tree(), after);
    assert!(world.redo().is_none());
}

#[test]
fn redoing_reports_a_missing_file() {
    let world = World::new(&["a.mkv"]);
    let settings = Settings {
        organize: false,
        ..Settings::default()
    };
    world.apply(&world.plan(&settings, |f| identified(f, "b")));
    world.undo();
    fs::remove_file(world.root().join("a.mkv")).unwrap();
    let report = world.redo().unwrap();
    assert_eq!((report.moves.len(), report.failures.len()), (0, 1));
}

#[test]
fn without_organizing_files_stay_in_their_folder() {
    let world = World::new(&FILES);
    let settings = Settings {
        organize: false,
        library_root: Some("/ne/doit/pas/servir".into()),
        ..Settings::default()
    };
    world.apply(&world.plan(&settings, |f| identified(f, "X")));
    let after = world.tree();
    assert_eq!(after["X (1999).mkv"], FILES[0]);
    assert_eq!(after["dl/X - S01-E02 - Titre 2.mkv"], FILES[2]);
}

#[test]
fn swaps_names_and_changes_case() {
    let world = World::new(&["a.mkv", "b.mkv", "casse.mkv"]);
    let before = world.tree();
    let settings = Settings {
        organize: false,
        ..Settings::default()
    };
    let plan = world.plan(&settings, |f| {
        identified(
            f,
            match f.file.file_name().as_str() {
                "a.mkv" => "b",
                "b.mkv" => "a",
                _ => "CASSE",
            },
        )
    });
    let report = world.apply(&plan);
    assert_eq!(report.failures, []);
    let after = world.tree();
    assert_eq!(after["a.mkv"], "b.mkv");
    assert_eq!(after["b.mkv"], "a.mkv");
    assert_eq!(after["CASSE.mkv"], "casse.mkv");

    let batches = history(world.journal.read().unwrap());
    assert_eq!(
        batches[0].net_moves().len(),
        3,
        "temporary names stay hidden"
    );
    world.undo();
    assert_eq!(world.tree(), before);
    assert_eq!(world.redo().unwrap().failures, []);
    assert_eq!(world.tree(), after);
}

#[test]
fn a_file_appearing_after_the_preview_is_never_overwritten() {
    let world = World::new(&["a.mkv", "a.srt", "b.mkv"]);
    let settings = Settings {
        organize: false,
        ..Settings::default()
    };
    // a -> b passe par un nom temporaire puisque b part vers c.
    let plan = world.plan(&settings, |f| {
        identified(
            f,
            if f.file.file_name() == "a.mkv" {
                "b"
            } else {
                "c"
            },
        )
    });
    assert!(plan.items.iter().all(|i| i.status == PlanStatus::Ready));
    fs::write(world.root().join("c.mkv"), "intrus").unwrap();
    let report = world.apply(&plan);
    assert_eq!(report.failures.len(), 2);
    let after = world.tree();
    assert_eq!(after["c.mkv"], "intrus");
    assert_eq!(after["b.mkv"], "b.mkv");
    assert_eq!(after["a.mkv"], "a.mkv");
    assert_eq!(after["a.srt"], "a.srt");
    assert_eq!(after.len(), 4, "no temporary file is left behind");
}

#[test]
fn recovers_from_an_interruption() {
    let world = World::new(&["moved.mkv", "waiting.mkv"]);
    let before = world.tree();
    let root = world.root();
    let planned = |step, from: &str, to: &str| JournalEvent::Planned {
        batch: 1,
        step,
        from: root.join(from),
        to: root.join(to),
    };
    // Arrêt brutal : le premier déplacement a eu lieu sans être confirmé, le
    // second était seulement annoncé.
    world
        .journal
        .append(&planned(0, "moved.mkv", "new.mkv"))
        .unwrap();
    fs::rename(root.join("moved.mkv"), root.join("new.mkv")).unwrap();
    world
        .journal
        .append(&planned(1, "waiting.mkv", "other.mkv"))
        .unwrap();
    let journal = world.dir.path().join("journal.jsonl");
    let mut text = fs::read_to_string(&journal).unwrap();
    text.push_str("\n{\"event\":\"plan");
    fs::write(&journal, text).unwrap();

    assert_eq!(world.undo(), 1);
    assert_eq!(world.tree(), before);
}

#[test]
fn hides_nothing_when_two_files_want_one_name() {
    let world = World::new(&["Dune.1984.mkv", "dl/Dune.1984.mkv"]);
    let plan = world.plan(&Settings::default(), |f| identified(f, "Dune"));
    assert!(
        plan.items
            .iter()
            .all(|i| matches!(i.status, PlanStatus::Blocked(_)))
    );
    assert_eq!(world.scan()[0].parsed.kind, MediaKind::Movie);
    let before = world.tree();
    world.apply(&plan);
    assert_eq!(world.tree(), before);
}
