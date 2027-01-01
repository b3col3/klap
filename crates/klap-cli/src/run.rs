use std::{
    collections::HashMap,
    error::Error,
    io::{IsTerminal as _, Write as _},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use futures::StreamExt as _;
use jiff::{Timestamp, tz::TimeZone};
use klap_application::{
    IdentifyRequest, Originals, Outcome, PreviewInput, ProcessReport, ScannedFile, Settings,
    TrackJob, history, needed_space,
};
use klap_domain::{
    Identification, MediaKind, PlanStatus, RenamePlan, TrackChoice, TrackEdit, TrackRules,
    VideoTags, select_tracks,
};
use klap_infrastructure::Backend;
use serde_json::{Value, json};

use crate::{Cli, Command, Options, messages};

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Comme `println!`, mais s'arrête sans bruit si le lecteur est parti
/// (`klap-cli historique | head`).
macro_rules! out {
    ($($text:tt)*) => {
        if writeln!(std::io::stdout(), $($text)*).is_err() {
            std::process::exit(1);
        }
    };
}

const TO_CHECK: u8 = 2;
const SHOWN_BATCHES: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Ready,
    Unchanged,
    /// Laissée en place, avec la raison.
    Check(String),
}

#[derive(Debug)]
pub struct Line {
    pub source: PathBuf,
    pub destination: Option<PathBuf>,
    pub state: State,
    pub tags: bool,
    pub removed: usize,
}

/// Ce que `renommer` fera du dossier.
#[derive(Debug, Default)]
pub struct Analysis {
    pub lines: Vec<Line>,
    pub plan: RenamePlan,
    pub jobs: Vec<TrackJob>,
    pub originals: Originals,
}

impl Analysis {
    fn count(&self, accept: impl Fn(&State) -> bool) -> usize {
        self.lines.iter().filter(|l| accept(&l.state)).count()
    }

    fn code(&self) -> ExitCode {
        if self.count(|s| matches!(s, State::Check(_))) > 0 {
            ExitCode::from(TO_CHECK)
        } else {
            ExitCode::SUCCESS
        }
    }
}

pub async fn run(cli: Cli, backend: Backend) -> Result<ExitCode> {
    let json = cli.json;
    match cli.command {
        Command::Apercu { dossier, options } => {
            let analysis = analyse(&backend, &dossier, &options).await?;
            if json {
                print_json(&analysis_json(&analysis))?;
            } else {
                show(&analysis, &dossier);
            }
            Ok(analysis.code())
        }
        Command::Renommer {
            dossier,
            options,
            oui,
        } => rename(backend, &dossier, &options, oui, json).await,
        Command::Annuler => undo(&backend, json),
        Command::Retablir => redo(&backend, json),
        Command::Historique => show_history(&backend, json),
        Command::Chercher {
            titre,
            kind,
            source,
        } => {
            let settings = backend.settings.load()?;
            let kind = MediaKind::from(kind);
            let source = source.map_or(settings.source(kind).provider(), Into::into);
            let found = backend
                .identify
                .search_manually(&titre, kind, true, source, &settings)
                .await
                .map_err(|e| messages::provider(&e))?;
            if json {
                print_json(&json!(found))?;
            } else if found.is_empty() {
                out!("Aucun résultat.");
            } else {
                for media in found {
                    let year = media.year.map(|y| format!(" ({y})")).unwrap_or_default();
                    let kind = messages::kind(media.kind);
                    let (source, id) = (media.provider, media.id);
                    out!("{}{year} · {kind} · {source} {id}", media.title);
                }
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn apply_options(mut settings: Settings, options: &Options) -> Result<Settings> {
    if let Some(folder) = &options.vers {
        settings.library_root = Some(std::path::absolute(folder)?);
        settings.organize = true;
    }
    settings.subfolders |= options.sous_dossiers;
    settings.organize &= !options.sans_ranger;
    settings.write_tags &= !options.sans_metadonnees;
    if let Some(originals) = options.originaux {
        settings.originals = originals.into();
    }
    Ok(settings)
}

pub async fn analyse(backend: &Backend, folder: &Path, options: &Options) -> Result<Analysis> {
    let root = std::path::absolute(folder)?;
    if !root.is_dir() {
        return Err(format!("dossier introuvable : {}", root.display()).into());
    }
    let settings = apply_options(backend.settings.load()?, options)?;
    let mut files = backend.scan.run(&root, settings.subfolders)?;
    if let Some(kind) = options.kind {
        for file in &mut files {
            file.parsed.kind = kind.into();
        }
    }
    let requests = files
        .iter()
        .enumerate()
        .map(|(index, file)| {
            let request = IdentifyRequest {
                parsed: file.parsed.clone(),
                kind_locked: options.kind.is_some(),
                source: options.source.map(Into::into),
                known: None,
            };
            (index, request)
        })
        .collect();
    let mut outcomes = HashMap::new();
    let mut results = backend
        .identify
        .identify_all(requests, settings.clone())
        .boxed();
    while let Some((index, outcome)) = results.next().await {
        outcomes.insert(index, outcome);
        progress(&format!("Recherche : {}/{}", outcomes.len(), files.len()));
    }
    progress("");
    Ok(build(backend, &root, &files, &outcomes, &settings))
}

fn build(
    backend: &Backend,
    root: &Path,
    files: &[ScannedFile],
    outcomes: &HashMap<usize, Outcome>,
    settings: &Settings,
) -> Analysis {
    let matched = |index: usize| match outcomes.get(&index) {
        Some(Outcome::Matched(identification)) => Some(identification.as_ref()),
        _ => None,
    };
    let inputs = files.iter().enumerate().filter_map(|(index, file)| {
        Some(PreviewInput {
            file: &file.file,
            release: &file.parsed.release,
            identification: matched(index)?,
        })
    });
    let preview = backend.preview.run(inputs, root, settings);
    let items: HashMap<&Path, _> = preview
        .plan
        .items
        .iter()
        .map(|i| (i.source.as_path(), i))
        .collect();
    let issues: HashMap<&Path, _> = preview
        .issues
        .iter()
        .map(|(path, issue)| (path.as_path(), issue))
        .collect();

    let mut analysis = Analysis {
        originals: settings.originals,
        ..Analysis::default()
    };
    for (index, file) in files.iter().enumerate() {
        let source = file.file.path.as_path();
        let mut line = Line {
            source: source.to_owned(),
            destination: None,
            state: State::Unchanged,
            tags: false,
            removed: 0,
        };
        line.state = match outcomes.get(&index) {
            Some(Outcome::Review { reason, .. }) => State::Check(messages::review(reason)),
            Some(Outcome::Failed(error)) => State::Check(messages::provider(error)),
            Some(Outcome::Matched(_)) | None => match (items.get(source), issues.get(source)) {
                (Some(item), _) => {
                    line.destination = Some(item.destination.clone());
                    match &item.status {
                        PlanStatus::Ready => State::Ready,
                        PlanStatus::Unchanged => State::Unchanged,
                        PlanStatus::Blocked(blocker) => State::Check(messages::blocker(blocker)),
                    }
                }
                (None, Some(issue)) => State::Check(messages::preview(issue)),
                (None, None) => State::Check("identification interrompue".into()),
            },
        };
        if let Some(identification) = matched(index)
            && !matches!(line.state, State::Check(_))
            && let Some(job) = job(backend, file, identification, settings)
        {
            line.tags = job.tags.is_some();
            line.removed = job.edit.remove.len();
            line.state = State::Ready;
            analysis.jobs.push(job);
        }
        analysis.lines.push(line);
    }
    analysis.plan = preview.plan;
    analysis
}

/// Copie à faire pour cette vidéo, selon les réglages.
fn job(
    backend: &Backend,
    file: &ScannedFile,
    identification: &Identification,
    settings: &Settings,
) -> Option<TrackJob> {
    let rules = settings.tracks(identification.kind);
    if !settings.write_tags && *rules == TrackRules::default() {
        return None;
    }
    // Une vidéo illisible est seulement renommée.
    let content = backend.tracks.read(&file.file.path).ok()??;
    let states = select_tracks(&content.tracks, rules, &TrackChoice::default());
    let edit = TrackEdit::new(&content.tracks, &states);
    let tags = settings
        .write_tags
        .then(|| VideoTags::missing(identification, &content.tags))
        .flatten();
    (!edit.is_empty() || tags.is_some()).then(|| TrackJob {
        video: file.file.path.clone(),
        size: file.file.size,
        edit,
        tags,
    })
}

async fn rename(
    backend: Backend,
    folder: &Path,
    options: &Options,
    yes: bool,
    json: bool,
) -> Result<ExitCode> {
    let interactive = std::io::stdin().is_terminal() && !json;
    if !yes && !interactive {
        return Err("sans terminal ou avec --json, ajoutez --oui pour confirmer".into());
    }
    let analysis = analyse(&backend, folder, options).await?;
    if !json {
        show(&analysis, folder);
    }
    let ready = analysis.count(|s| *s == State::Ready);
    if ready > 0 && !yes && !confirm(ready)? {
        out!("Rien n'a été modifié.");
        return Ok(ExitCode::SUCCESS);
    }
    let code = analysis.code();
    let report = if ready > 0 {
        execute(&backend, &analysis).await?
    } else {
        ProcessReport::default()
    };
    let failures: Vec<_> = report
        .failures
        .iter()
        .chain(&report.rename.failures)
        .collect();
    if json {
        let moves = |m: &klap_domain::Move| json!({ "de": m.from, "vers": m.to });
        let failure = |(path, error): &&(PathBuf, _)| json!({ "fichier": path, "erreur": format!("{error}") });
        let mut value = analysis_json(&analysis);
        value["renommees"] = report.rename.renamed.iter().map(moves).collect();
        value["completees"] = json!(report.cleaned);
        value["echecs"] = failures.iter().map(failure).collect();
        value["arrete"] = json!(report.cancelled);
        print_json(&value)?;
    } else {
        if ready > 0 {
            out!("{} vidéo(s) renommée(s).", report.rename.renamed.len());
        }
        if !report.cleaned.is_empty() {
            let copies = report.cleaned.len();
            let fate = match analysis.originals {
                Originals::Delete => "ont été supprimés",
                Originals::Trash => "sont dans la corbeille",
            };
            out!("{copies} vidéo(s) recopiée(s) ; les originaux {fate}.");
        }
        for (path, error) in &failures {
            eprintln!("Échec : {} ({error})", path.display());
        }
        if report.cancelled {
            eprintln!("Arrêté : les vidéos restantes n'ont pas changé.");
        }
    }
    if report.cancelled || !failures.is_empty() {
        return Ok(ExitCode::FAILURE);
    }
    Ok(code)
}

/// `Ctrl+C` abandonne la copie en cours sans laisser de fichier partiel.
pub async fn execute(backend: &Backend, analysis: &Analysis) -> Result<ProcessReport> {
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let listener = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            stop.store(true, Ordering::Relaxed);
        }
    });
    let (process, plan, jobs) = (
        backend.process.clone(),
        analysis.plan.clone(),
        analysis.jobs.clone(),
    );
    let originals = analysis.originals;
    let report = tokio::task::spawn_blocking(move || {
        let follow = |p: klap_application::Progress| {
            let percent = p.fraction * 100.0;
            progress(&format!(
                "Copie {}/{} : {percent:.0} %",
                p.done + 1,
                p.total
            ));
        };
        process.run(&plan, &jobs, originals, &follow, &cancel)
    })
    .await?;
    listener.abort();
    progress("");
    Ok(report?)
}

fn undo(backend: &Backend, json: bool) -> Result<ExitCode> {
    let Some(report) = backend.undo.run()? else {
        if json {
            print_json(&json!({ "restaures": 0, "echecs": [] }))?;
        } else {
            out!("Rien à annuler.");
        }
        return Ok(ExitCode::SUCCESS);
    };
    if json {
        let failures: Vec<Value> = report
            .failures
            .iter()
            .map(|(path, error)| json!({ "fichier": path, "erreur": error.to_string() }))
            .collect();
        print_json(&json!({ "restaures": report.restored, "echecs": failures }))?;
    } else {
        out!("{} fichier(s) ont retrouvé leur nom.", report.restored);
        for (path, error) in &report.failures {
            eprintln!("Échec : {} ({error})", path.display());
        }
    }
    Ok(if report.failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Ne touche qu'aux noms, comme `undo`.
fn redo(backend: &Backend, json: bool) -> Result<ExitCode> {
    let batches = history(backend.journal.read()?);
    let report = match batches.iter().rfind(|b| b.can_redo()) {
        Some(batch) => backend.redo.run(batch.id)?,
        None => None,
    };
    let Some(report) = report else {
        if json {
            print_json(&json!({ "renommes": 0, "echecs": [] }))?;
        } else {
            out!("Rien à rétablir.");
        }
        return Ok(ExitCode::SUCCESS);
    };
    if json {
        let failures: Vec<Value> = report
            .failures
            .iter()
            .map(|(path, error)| json!({ "fichier": path, "erreur": error.to_string() }))
            .collect();
        print_json(&json!({ "renommes": report.moves.len(), "echecs": failures }))?;
    } else {
        out!("{} fichier(s) renommé(s) de nouveau.", report.moves.len());
        for (path, error) in &report.failures {
            eprintln!("Échec : {} ({error})", path.display());
        }
    }
    Ok(if report.failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn show_history(backend: &Backend, json: bool) -> Result<ExitCode> {
    let batches = history(backend.journal.read()?);
    let recent = batches.iter().rev().take(SHOWN_BATCHES);
    if json {
        let batches: Vec<Value> = recent
            .map(|batch| {
                let moves = batch.moves();
                let moves = moves.iter().map(|m| json!({ "de": m.from, "vers": m.to }));
                json!({
                    "date": date(batch.id),
                    "annule": batch.undone,
                    "retabli": batch.redone,
                    "fichiers": moves.collect::<Vec<_>>(),
                })
            })
            .collect();
        print_json(&json!(batches))?;
        return Ok(ExitCode::SUCCESS);
    }
    if batches.is_empty() {
        out!("Aucun renommage.");
    }
    for batch in recent {
        let undone = match (batch.undone, batch.redone) {
            (_, true) => " (annulé, puis rétabli)",
            (true, false) => " (annulé)",
            (false, false) => "",
        };
        out!("{}{undone}", date(batch.id));
        for step in batch.moves() {
            out!("  {}\n    → {}", step.from.display(), step.to.display());
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn date(id: u64) -> String {
    let instant = i64::try_from(id).ok();
    instant
        .and_then(|ms| Timestamp::from_millisecond(ms).ok())
        .map(|t| {
            let local = t.to_zoned_datetime(TimeZone::system());
            local.strftime("%Y-%m-%d %H:%M").to_string()
        })
        .unwrap_or_default()
}

fn show(analysis: &Analysis, folder: &Path) {
    let root = std::path::absolute(folder).unwrap_or_default();
    let short = |path: &Path| {
        path.strip_prefix(&root)
            .unwrap_or(path)
            .display()
            .to_string()
    };
    for line in &analysis.lines {
        let name = short(&line.source);
        match &line.state {
            State::Unchanged => out!("=  {name}"),
            State::Check(reason) => out!("?  {name}\n     {reason}"),
            State::Ready => {
                out!("✓  {name}");
                if let Some(new) = &line.destination
                    && *new != line.source
                {
                    out!("   → {}", short(new));
                }
                let mut changes = Vec::new();
                if line.tags {
                    changes.push("métadonnées complétées".to_owned());
                }
                if line.removed > 0 {
                    changes.push(format!("{} piste(s) retirée(s)", line.removed));
                }
                if !changes.is_empty() {
                    out!("     {}", changes.join(", "));
                }
            }
        }
    }
    let ready = analysis.count(|s| *s == State::Ready);
    let check = analysis.count(|s| matches!(s, State::Check(_)));
    let same = analysis.count(|s| *s == State::Unchanged);
    out!("\n{ready} prête(s), {same} déjà à jour, {check} à vérifier.");
    if !analysis.jobs.is_empty() {
        let fate = match analysis.originals {
            Originals::Delete => "seront supprimés définitivement",
            Originals::Trash => "iront à la corbeille",
        };
        let tenths = needed_space(&analysis.jobs, analysis.originals).div_ceil(100_000_000);
        out!(
            "{} vidéo(s) à recopier : il faut environ {},{} Go libres. Les originaux \
             {fate}.",
            analysis.jobs.len(),
            tenths / 10,
            tenths % 10
        );
    }
}

fn analysis_json(analysis: &Analysis) -> Value {
    let lines: Vec<Value> = analysis
        .lines
        .iter()
        .map(|line| {
            let (state, reason) = match &line.state {
                State::Ready => ("pret", None),
                State::Unchanged => ("a_jour", None),
                State::Check(reason) => ("a_verifier", Some(reason)),
            };
            json!({
                "source": line.source,
                "destination": line.destination,
                "etat": state,
                "raison": reason,
                "metadonnees": line.tags,
                "pistes_retirees": line.removed,
            })
        })
        .collect();
    json!({ "videos": lines })
}

fn print_json(value: &Value) -> Result<()> {
    out!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn confirm(count: usize) -> Result<bool> {
    print!("Traiter {count} vidéo(s) ? [o/N] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(matches!(
        answer.trim().to_lowercase().as_str(),
        "o" | "oui" | "y" | "yes"
    ))
}

/// Ligne d'avancement, réécrite sur place ; un texte vide l'efface.
fn progress(text: &str) {
    if std::io::stderr().is_terminal() {
        eprint!("\r\x1b[K{text}");
    }
}
