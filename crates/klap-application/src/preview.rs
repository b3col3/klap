use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use klap_domain::{
    Episode, Identification, MediaFile, MediaKind, MediaMatch, PlanRequest, ProviderId,
    ReleaseInfo, RenamePlan, RenameTemplate, RenderError, TemplateError, destination_for,
};

use crate::{FileMover, Settings};

pub struct PreviewInput<'a> {
    pub file: &'a MediaFile,
    pub release: &'a ReleaseInfo,
    pub identification: &'a Identification,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewIssue {
    Template(TemplateError),
    Render(RenderError),
}

/// Plan de renommage, plus les fichiers dont le nom n'a pas pu être calculé.
#[derive(Debug, Clone, Default)]
pub struct Preview {
    pub plan: RenamePlan,
    pub issues: Vec<(PathBuf, PreviewIssue)>,
}

/// Calcule les nouveaux noms et leurs conflits, sans rien modifier.
#[derive(Clone)]
pub struct BuildRenamePlan {
    mover: Arc<dyn FileMover>,
}

impl BuildRenamePlan {
    pub fn new(mover: Arc<dyn FileMover>) -> Self {
        Self { mover }
    }

    pub fn run<'a>(
        &self,
        inputs: impl IntoIterator<Item = PreviewInput<'a>>,
        scanned_root: &Path,
        settings: &Settings,
    ) -> Preview {
        let roots = MediaKind::ALL.map(|kind| (kind, settings.root_for(kind, scanned_root)));
        let templates = MediaKind::ALL.map(|kind| (kind, settings.template(kind)));

        let mut requests = Vec::new();
        let mut issues = Vec::new();
        for input in inputs {
            let root = roots
                .iter()
                .find(|(kind, _)| settings.organize && *kind == input.identification.kind)
                .map(|(_, root)| root.as_path());
            match destination(&input, &templates, root) {
                Ok(destination) => requests.push(PlanRequest {
                    file: input.file.clone(),
                    destination,
                }),
                Err(issue) => issues.push((input.file.path.clone(), issue)),
            }
        }
        Preview {
            plan: RenamePlan::build(requests, |to, from| self.mover.is_occupied(to, from)),
            issues,
        }
    }
}

type Templates = [(MediaKind, Result<RenameTemplate, TemplateError>); 3];

fn destination(
    input: &PreviewInput<'_>,
    templates: &Templates,
    root: Option<&Path>,
) -> Result<PathBuf, PreviewIssue> {
    let kind = input.identification.kind;
    let template = templates
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, t)| t.as_ref())
        .ok_or(PreviewIssue::Template(TemplateError::Empty))?
        .map_err(|e| PreviewIssue::Template(e.clone()))?;
    let components = if root.is_some() {
        template.render(input.identification, input.release)
    } else {
        // Un dossier incalculable ne doit pas gêner un renommage sur place.
        template
            .render_file_name(input.identification, input.release)
            .map(|name| vec![name])
    }
    .map_err(PreviewIssue::Render)?;
    destination_for(&input.file.path, &components, root)
        .ok_or(PreviewIssue::Render(RenderError::EmptyName))
}

/// Exemple affiché sous un modèle en cours d'édition.
pub fn sample_name(source: &str, kind: MediaKind, organize: bool) -> Result<String, PreviewIssue> {
    let template = RenameTemplate::parse(source, kind).map_err(PreviewIssue::Template)?;
    let (title, original, year) = match kind {
        MediaKind::Movie => ("Le Voyage de Chihiro", "千と千尋の神隠し", 2001),
        MediaKind::Series => ("Dark", "Dark", 2017),
        MediaKind::Anime => ("L'Attaque des Titans", "進撃の巨人", 2013),
    };
    let episodes = match kind {
        MediaKind::Movie => vec![],
        _ => vec![Episode {
            season: 2,
            number: 3,
            absolute: Some(28),
            title: Some("Fantômes".into()),
            id: None,
            aired: None,
        }],
    };
    let identification = Identification {
        media: MediaMatch {
            provider: ProviderId::Tmdb,
            id: String::new(),
            kind,
            title: title.into(),
            original_title: Some(original.into()),
            aliases: vec![],
            year: Some(year),
            overview: None,
            poster_url: None,
            links: klap_domain::Links::default(),
        },
        kind,
        episodes,
    };
    let release = ReleaseInfo {
        resolution: Some("1080p".into()),
        source: Some("Blu-ray".into()),
        codec: Some("H.265".into()),
        group: Some("GROUPE".into()),
    };
    let name = if organize {
        template
            .render(&identification, &release)
            .map(|c| c.join("/"))
    } else {
        template.render_file_name(&identification, &release)
    }
    .map_err(PreviewIssue::Render)?;
    Ok(format!("{name}.mkv"))
}
