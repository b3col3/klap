//! Klap en ligne de commande.

mod messages;
mod run;
#[cfg(test)]
mod tests;

use std::{path::PathBuf, process::ExitCode};

use clap::{Args, Parser, Subcommand, ValueEnum};
use klap_application::{EpisodeSource, Originals};
use klap_domain::{MediaKind, ProviderId};
use klap_infrastructure::Backend;
use tracing_subscriber::EnvFilter;

/// Renomme et range films, séries et animes.
///
/// Les réglages, la clé TMDB et l'historique sont ceux de l'application Klap.
///
/// Codes de sortie : 0 tout est fait, 1 erreur, 2 des vidéos sont à vérifier.
#[derive(Parser)]
#[command(name = "klap-cli", version)]
struct Cli {
    /// Écrire le résultat en JSON
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Montrer les nouveaux noms sans rien modifier
    Apercu {
        /// Dossier à analyser
        dossier: PathBuf,
        #[command(flatten)]
        options: Options,
    },
    /// Renommer les vidéos reconnues, après confirmation
    Renommer {
        /// Dossier à analyser
        dossier: PathBuf,
        #[command(flatten)]
        options: Options,
        /// Ne pas demander de confirmation
        #[arg(long, short = 'y')]
        oui: bool,
    },
    /// Annuler le dernier renommage
    Annuler,
    /// Refaire le dernier renommage annulé
    Retablir,
    /// Lister les derniers renommages
    Historique,
    /// Chercher une œuvre
    Chercher {
        titre: String,
        #[arg(long = "type", value_enum, default_value = "film")]
        kind: Kind,
        #[arg(long, value_enum)]
        source: Option<SearchSource>,
    },
}

/// Remplacent les réglages de l'application, pour cette commande seulement.
#[derive(Args, Clone, Default)]
struct Options {
    /// Inclure les sous-dossiers
    #[arg(long)]
    sous_dossiers: bool,
    /// Dossier de rangement
    #[arg(long, value_name = "DOSSIER")]
    vers: Option<PathBuf>,
    /// Type de toutes les vidéos ; sinon, il est deviné
    #[arg(long = "type", value_enum)]
    kind: Option<Kind>,
    /// Source des titres
    #[arg(long, value_enum)]
    source: Option<Source>,
    /// Renommer sans changer de dossier
    #[arg(long, conflicts_with = "vers")]
    sans_ranger: bool,
    /// Ne pas compléter les métadonnées des vidéos
    #[arg(long)]
    sans_metadonnees: bool,
    /// Sort des originaux des vidéos recopiées ; par défaut, celui des réglages
    #[arg(long, value_enum)]
    originaux: Option<Fate>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Fate {
    /// Supprimer définitivement, une fois la copie vérifiée
    Supprimer,
    /// Mettre à la corbeille
    Corbeille,
}

impl From<Fate> for Originals {
    fn from(fate: Fate) -> Self {
        match fate {
            Fate::Supprimer => Self::Delete,
            Fate::Corbeille => Self::Trash,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Kind {
    Film,
    Serie,
    Anime,
}

impl From<Kind> for MediaKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Film => Self::Movie,
            Kind::Serie => Self::Series,
            Kind::Anime => Self::Anime,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Source {
    Tmdb,
    Tvdb,
}

impl From<Source> for EpisodeSource {
    fn from(source: Source) -> Self {
        match source {
            Source::Tmdb => Self::Tmdb,
            Source::Tvdb => Self::Tvdb,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum SearchSource {
    Tmdb,
    Tvdb,
    Anilist,
}

impl From<SearchSource> for ProviderId {
    fn from(source: SearchSource) -> Self {
        match source {
            SearchSource::Tmdb => Self::Tmdb,
            SearchSource::Tvdb => Self::Tvdb,
            SearchSource::Anilist => Self::AniList,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("error")),
        )
        .with_writer(std::io::stderr)
        .init();
    match start(cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Erreur : {error}");
            ExitCode::FAILURE
        }
    }
}

fn start(cli: Cli) -> run::Result<ExitCode> {
    let runtime = tokio::runtime::Runtime::new()?;
    let backend = Backend::open()?.0;
    runtime.block_on(run::run(cli, backend))
}
