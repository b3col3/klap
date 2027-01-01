use std::{fs, path::Path, sync::Arc};

use async_trait::async_trait;
use clap::{CommandFactory as _, Parser as _};
use klap_application::{
    MetadataProvider, PortError, ProviderError, Providers, SearchQuery, TitleLanguage, Trash,
};
use klap_domain::{Episode, Links, MediaKind, MediaMatch, ProviderId};
use klap_infrastructure::{AppPaths, Backend};

use crate::{
    Cli, Command, Options, Source,
    run::{State, analyse, execute, run},
};

/// Ne connaît que Matrix.
struct Catalogue(ProviderId);

#[async_trait]
impl MetadataProvider for Catalogue {
    fn id(&self) -> ProviderId {
        self.0
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<MediaMatch>, ProviderError> {
        if self.0 == ProviderId::Tmdb && query.title == "Panne" {
            return Err(ProviderError::MissingKey(self.0));
        }
        let matrix = MediaMatch {
            provider: self.0,
            id: "603".into(),
            kind: MediaKind::Movie,
            title: "Matrix".into(),
            original_title: None,
            aliases: vec![],
            year: Some(1999),
            overview: None,
            poster_url: None,
            links: Links::default(),
        };
        let found = query.title == "Matrix" && query.kind == MediaKind::Movie;
        Ok(found.then_some(matrix).into_iter().collect())
    }

    async fn episodes(
        &self,
        _: &MediaMatch,
        _: TitleLanguage,
    ) -> Result<Vec<Episode>, ProviderError> {
        Ok(vec![])
    }
}

struct NoTrash;

impl Trash for NoTrash {
    fn send(&self, _: &Path) -> Result<(), PortError> {
        Err(PortError::new("unused"))
    }
    fn delete(&self, _: &Path) -> Result<(), PortError> {
        Err(PortError::new("unused"))
    }
}

fn backend(dir: &Path) -> Backend {
    let paths = AppPaths {
        settings: dir.join("settings.toml"),
        journal: dir.join("journal.jsonl"),
        cache: dir.join("cache"),
    };
    let provider = |id| Arc::new(Catalogue(id)) as Arc<dyn MetadataProvider>;
    let providers = Providers {
        tmdb: provider(ProviderId::Tmdb),
        tvdb: provider(ProviderId::Tvdb),
        anilist: provider(ProviderId::AniList),
    };
    Backend::new(paths, providers, Arc::new(NoTrash))
}

#[test]
fn arguments_are_consistent() {
    Cli::command().debug_assert();
    let cli = Cli::parse_from([
        "klap-cli",
        "renommer",
        "x",
        "--type",
        "serie",
        "--source",
        "tvdb",
        "--json",
        "--oui",
        "--originaux",
        "corbeille",
    ]);
    assert!(cli.json);
    assert!(matches!(cli.command, Command::Renommer { oui: true, .. }));
    assert!(Cli::try_parse_from(["klap-cli", "apercu"]).is_err());
}

#[tokio::test]
async fn previews_renames_and_undoes() {
    let dir = tempfile::tempdir().unwrap();
    let videos = dir.path().join("videos");
    fs::create_dir(&videos).unwrap();
    for name in ["Matrix.1999.avi", "Inconnu.2001.avi", "Panne.2002.avi"] {
        fs::write(videos.join(name), name).unwrap();
    }
    let backend = backend(dir.path());
    let options = Options::default();
    let analysis = analyse(&backend, &videos, &options).await.unwrap();
    let states: Vec<_> = analysis.lines.iter().map(|l| l.state.clone()).collect();
    assert_eq!(states.iter().filter(|s| **s == State::Ready).count(), 1);
    assert!(
        states
            .iter()
            .any(|s| matches!(s, State::Check(reason) if reason.contains("--source tvdb")))
    );
    assert!(
        videos.join("Matrix.1999.avi").exists(),
        "a preview only reads"
    );

    let report = execute(&backend, &analysis).await.unwrap();
    assert_eq!(report.rename.renamed.len(), 1);
    assert!(videos.join("Films/Matrix (1999).avi").exists());
    assert!(videos.join("Inconnu.2001.avi").exists());

    let options = Options {
        sous_dossiers: true,
        source: Some(Source::Tvdb),
        ..Options::default()
    };
    let again = analyse(&backend, &videos, &options).await.unwrap();
    assert!(again.lines.iter().any(|l| l.state == State::Unchanged));
    assert!(again.lines.iter().all(|l| l.state != State::Ready));

    for (command, name) in [
        ("annuler", "Matrix.1999.avi"),
        ("retablir", "Films/Matrix (1999).avi"),
        // Rien de plus à refaire.
        ("retablir", "Films/Matrix (1999).avi"),
    ] {
        let cli = Cli::parse_from(["klap-cli", command]);
        let backend = self::backend(dir.path());
        let code = run(cli, backend).await.unwrap();
        assert_eq!(
            format!("{code:?}"),
            format!("{:?}", std::process::ExitCode::SUCCESS)
        );
        assert!(videos.join(name).exists(), "{command}");
    }
}
