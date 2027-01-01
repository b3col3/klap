//! Entités et règles métier de Klap. Aucune entrée/sortie dans cette crate.

mod episodes;
mod matching;
mod media;
mod plan;
mod sanitize;
mod tags;
mod template;
mod tracks;

pub use episodes::{EpisodeIssue, counterpart, resolve_episodes};
pub use matching::{Verdict, judge, normalize, rank, series_key, similarity, split_season_suffix};
pub use media::{
    Episode, Identification, Links, MediaFile, MediaKind, MediaMatch, ParsedName, ProviderId,
    ReleaseInfo,
};
pub use plan::{Blocker, Move, PlanItem, PlanRequest, PlanStatus, RenamePlan, destination_for};
pub use sanitize::sanitize_component;
pub use tags::{VideoTags, WORK as WORK_LEVEL};
pub use template::{RenameTemplate, RenderError, TemplateError, Variable};
pub use tracks::{
    Language, Track, TrackChoice, TrackEdit, TrackKey, TrackKind, TrackRules, TrackState,
    select_tracks, track_keys,
};
