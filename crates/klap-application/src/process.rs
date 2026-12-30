use std::{
    collections::HashSet,
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use klap_domain::{RenamePlan, TrackEdit};

use crate::{ApplyRenamePlan, ApplyReport, FileMover, PortError, TrackWriter, Trash};

/// Vidéo dont les pistes doivent changer.
#[derive(Debug, Clone)]
pub struct TrackJob {
    pub video: PathBuf,
    pub size: u64,
    pub edit: TrackEdit,
}

/// Avancement : vidéos déjà traitées, total, et part de la taille écrite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub fraction: f32,
}

#[derive(Debug, Clone, Default)]
pub struct ProcessReport {
    pub rename: ApplyReport,
    /// Vidéos réécrites, à leur emplacement d'avant le renommage.
    pub cleaned: Vec<PathBuf>,
    pub failures: Vec<(PathBuf, PortError)>,
    pub cancelled: bool,
}

/// Retire les pistes superflues, puis renomme.
///
/// Les pistes passent d'abord : l'original part à la corbeille sous son ancien
/// nom. Une vidéo dont les pistes n'ont pas pu changer n'est pas renommée.
#[derive(Clone)]
pub struct ProcessVideos {
    mover: Arc<dyn FileMover>,
    writer: Arc<dyn TrackWriter>,
    trash: Arc<dyn Trash>,
    apply: ApplyRenamePlan,
}

impl ProcessVideos {
    pub fn new(
        mover: Arc<dyn FileMover>,
        writer: Arc<dyn TrackWriter>,
        trash: Arc<dyn Trash>,
        apply: ApplyRenamePlan,
    ) -> Self {
        Self {
            mover,
            writer,
            trash,
            apply,
        }
    }

    /// `cancel` arrête avant la vidéo suivante et abandonne celle en cours.
    /// Seules les vidéos déjà réécrites sont alors renommées.
    pub fn run(
        &self,
        plan: &RenamePlan,
        jobs: &[TrackJob],
        progress: &dyn Fn(Progress),
        cancel: &AtomicBool,
    ) -> Result<ProcessReport, PortError> {
        let mut report = ProcessReport::default();
        let mut skipped: HashSet<&Path> = HashSet::new();
        #[allow(clippy::cast_precision_loss)]
        let total: f32 = jobs.iter().map(|j| j.size as f32).sum::<f32>().max(1.0);
        let mut before = 0.0;
        for (done, job) in jobs.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let size = job.size as f32;
            let advance = |part: f32| {
                progress(Progress {
                    done,
                    total: jobs.len(),
                    fraction: (before + part * size) / total,
                });
                !cancel.load(Ordering::Relaxed)
            };
            if !advance(0.0) {
                skipped.insert(&job.video);
                continue;
            }
            match self.clean(job, &advance) {
                Ok(()) => report.cleaned.push(job.video.clone()),
                Err(error) => {
                    skipped.insert(&job.video);
                    if !cancel.load(Ordering::Relaxed) {
                        report.failures.push((job.video.clone(), error));
                    }
                }
            }
            before += size;
        }

        report.cancelled = cancel.load(Ordering::Relaxed);
        let cleaned: HashSet<&PathBuf> = report.cleaned.iter().collect();
        let plan = RenamePlan {
            items: plan
                .ready()
                .filter(|i| !skipped.contains(i.source.as_path()))
                .filter(|i| !report.cancelled || cleaned.contains(&i.source))
                .cloned()
                .collect(),
        };
        if !plan.items.is_empty() {
            report.rename = self.apply.run(&plan)?;
        }
        Ok(report)
    }

    /// À tout moment, il reste une vidéo complète sous un nom visible.
    fn clean(&self, job: &TrackJob, progress: &dyn Fn(f32) -> bool) -> Result<(), PortError> {
        let video = &job.video;
        let partial = beside(video, |stem| {
            stem.push(".klap");
            "partial".into()
        });
        let extension = video.extension().unwrap_or_default().to_owned();
        let ready = beside(video, |stem| {
            stem.push(" (klap)");
            extension
        });
        if self.mover.exists(&ready) {
            return Err(PortError(format!(
                "a file is in the way: {}",
                ready.display()
            )));
        }
        self.writer.write(video, &partial, &job.edit, progress)?;
        if let Err(error) = self.mover.rename(&partial, &ready) {
            self.writer.discard(&partial);
            return Err(error);
        }
        if let Err(error) = self.trash.send(video) {
            // L'original n'est plus là : la copie est alors la seule vidéo.
            if self.mover.exists(video) {
                self.writer.discard(&ready);
                return Err(error);
            }
        }
        self.mover
            .rename(&ready, video)
            .map_err(|error| PortError(format!("{error} (the new video is {})", ready.display())))
    }
}

fn beside(video: &Path, change: impl FnOnce(&mut OsString) -> OsString) -> PathBuf {
    let mut name = video.file_stem().unwrap_or_default().to_owned();
    let extension = change(&mut name);
    if !extension.is_empty() {
        name.push(".");
        name.push(extension);
    }
    video.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, sync::Mutex};

    use klap_domain::{MediaFile, PlanRequest};

    use super::*;
    use crate::{JournalEvent, RenameJournal};

    /// Disque simulé, qui échoue à l'opération choisie.
    #[derive(Default)]
    struct Disk {
        files: Mutex<BTreeMap<PathBuf, &'static str>>,
        trash: Mutex<Vec<PathBuf>>,
        operations: Mutex<usize>,
        fail_at: Option<usize>,
    }

    impl Disk {
        fn step(&self) -> Result<(), PortError> {
            let mut operations = self.operations.lock().unwrap();
            *operations += 1;
            if self.fail_at == Some(*operations) {
                return Err(PortError::new("panne"));
            }
            Ok(())
        }
        fn names(&self) -> Vec<String> {
            let files = self.files.lock().unwrap();
            files
                .iter()
                .map(|(p, content)| format!("{}={content}", p.display()))
                .collect()
        }
    }

    impl FileMover for Disk {
        fn is_occupied(&self, _: &Path, _: &Path) -> bool {
            false
        }
        fn exists(&self, path: &Path) -> bool {
            self.files.lock().unwrap().contains_key(path)
        }
        fn rename(&self, from: &Path, to: &Path) -> Result<(), PortError> {
            self.step()?;
            let mut files = self.files.lock().unwrap();
            assert!(!files.contains_key(to), "never overwrites");
            let content = files.remove(from).ok_or(PortError::new("absent"))?;
            files.insert(to.into(), content);
            Ok(())
        }
        fn create_dirs(&self, _: &Path) -> Result<Vec<PathBuf>, PortError> {
            Ok(vec![])
        }
        fn remove_dir_if_empty(&self, _: &Path) {}
    }

    impl TrackWriter for Disk {
        fn write(
            &self,
            _: &Path,
            output: &Path,
            _: &TrackEdit,
            progress: &dyn Fn(f32) -> bool,
        ) -> Result<(), PortError> {
            self.step()?;
            if !progress(0.5) {
                return Err(PortError::new("stopped"));
            }
            self.files.lock().unwrap().insert(output.into(), "neuf");
            Ok(())
        }
        fn discard(&self, output: &Path) {
            assert_eq!(
                self.files.lock().unwrap().remove(output),
                Some("neuf"),
                "only a copy is ever deleted"
            );
        }
    }

    impl Trash for Disk {
        fn send(&self, path: &Path) -> Result<(), PortError> {
            self.step()?;
            assert_eq!(self.files.lock().unwrap().remove(path), Some("original"));
            self.trash.lock().unwrap().push(path.into());
            Ok(())
        }
    }

    #[derive(Default)]
    struct Journal(Mutex<Vec<JournalEvent>>);

    impl RenameJournal for Journal {
        fn append(&self, event: &JournalEvent) -> Result<(), PortError> {
            self.0.lock().unwrap().push(event.clone());
            Ok(())
        }
        fn read(&self) -> Result<Vec<JournalEvent>, PortError> {
            Ok(self.0.lock().unwrap().clone())
        }
    }

    fn run(fail_at: Option<usize>, cancel_after: Option<usize>) -> (Arc<Disk>, ProcessReport) {
        let names = ["a.mkv", "b.mkv", "c.mkv"];
        let disk = Arc::new(Disk {
            files: Mutex::new(names.map(|n| (n.into(), "original")).into()),
            fail_at,
            ..Disk::default()
        });
        // « c » change seulement de nom, « b » seulement de pistes.
        let requests = [("a.mkv", "A.mkv"), ("b.mkv", "b.mkv"), ("c.mkv", "C.mkv")];
        let plan = RenamePlan::build(
            requests
                .map(|(from, to)| PlanRequest {
                    file: MediaFile {
                        path: from.into(),
                        size: 1,
                        companions: vec![],
                    },
                    destination: to.into(),
                })
                .into(),
            |_, _| false,
        );
        let jobs = ["a.mkv", "b.mkv"].map(|video| TrackJob {
            video: video.into(),
            size: 10,
            edit: TrackEdit::default(),
        });
        let cancel = AtomicBool::new(false);
        let apply = ApplyRenamePlan::new(disk.clone(), Arc::new(Journal::default()));
        let process = ProcessVideos::new(disk.clone(), disk.clone(), disk.clone(), apply);
        let progress = |p: Progress| {
            assert!((0.0..=1.0).contains(&p.fraction));
            if cancel_after == Some(p.done) && p.fraction > 0.0 {
                cancel.store(true, Ordering::Relaxed);
            }
        };
        let report = process.run(&plan, &jobs, &progress, &cancel).unwrap();
        (disk, report)
    }

    #[test]
    fn cleans_then_renames() {
        let (disk, report) = run(None, None);
        assert_eq!(disk.names(), ["A.mkv=neuf", "C.mkv=original", "b.mkv=neuf"]);
        assert_eq!(disk.trash.lock().unwrap().len(), 2);
        assert_eq!((report.cleaned.len(), report.rename.renamed.len()), (2, 2));
        assert!(!report.cancelled && report.failures.is_empty());
    }

    #[test]
    fn a_failure_never_loses_a_video() {
        // Réécrire, montrer, jeter, remettre : l'échec tombe sur chaque étape.
        for step in 1..=4 {
            let (disk, report) = run(Some(step), None);
            assert_eq!(report.failures.len(), 1, "step {step}");
            let names = disk.names();
            let expected = if step == 4 {
                "a (klap).mkv=neuf"
            } else {
                "a.mkv=original"
            };
            assert!(
                names.iter().any(|n| n == expected),
                "step {step}: {names:?}"
            );
            assert_eq!(names.len(), 3, "step {step}: {names:?}");
            assert!(names.iter().any(|n| n == "b.mkv=neuf"), "the others go on");
        }
    }

    #[test]
    fn stopping_leaves_the_rest_untouched() {
        let (disk, report) = run(None, Some(0));
        assert!(report.cancelled && report.failures.is_empty());
        assert_eq!(
            disk.names(),
            ["a.mkv=original", "b.mkv=original", "c.mkv=original"]
        );
        let (disk, report) = run(None, Some(1));
        assert_eq!(report.cleaned, [PathBuf::from("a.mkv")]);
        assert_eq!(
            disk.names(),
            ["A.mkv=neuf", "b.mkv=original", "c.mkv=original"]
        );
    }
}
