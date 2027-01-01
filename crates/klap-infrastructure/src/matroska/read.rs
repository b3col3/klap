use std::{
    fs::File,
    io::{BufReader, Read as _, Seek as _, SeekFrom},
    path::Path,
};

use klap_application::VideoContent;
use klap_domain::{Language, Track, TrackKind, VideoTags, WORK_LEVEL};

use super::{
    MAX_IN_MEMORY, Problem,
    ebml::{Header, children, read_header},
    id,
};

/// Fichier Matroska positionné au début de son contenu.
pub struct Segment {
    pub file: BufReader<File>,
    /// En-tête EBML complet, à recopier tel quel.
    pub prologue: Vec<u8>,
    /// Origine des positions notées dans le fichier.
    pub start: u64,
    pub end: u64,
}

impl Segment {
    /// `None` si ce n'est pas un fichier Matroska.
    pub fn open(path: &Path) -> Result<Option<Self>, Problem> {
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        let mut magic = [0; 4];
        if length < 4 || file.read_exact(&mut magic).is_err() || magic != id::EBML.to_be_bytes() {
            return Ok(None);
        }
        file.rewind()?;
        // Petit tampon : on saute surtout d'un en-tête à l'autre.
        let mut file = BufReader::with_capacity(4096, file);
        let header = read_header(&mut file)?.ok_or(Problem::Damaged)?;
        let size = header.size.ok_or(Problem::UnknownSize)?;
        if size > 4096 {
            return Err(Problem::Damaged);
        }
        let start = header.length + size;
        file.rewind()?;
        let mut prologue = Vec::new();
        file.by_ref().take(start).read_to_end(&mut prologue)?;

        let segment = read_header(&mut file)?.ok_or(Problem::Damaged)?;
        if segment.id != id::SEGMENT {
            return Err(Problem::Damaged);
        }
        let start = start + segment.length;
        Ok(Some(Self {
            file,
            prologue,
            start,
            end: segment.size.map_or(length, |size| start + size),
        }))
    }

    /// En-tête de l'élément placé à `position`, puis position de ses données.
    pub fn header_at(&mut self, position: u64) -> Result<(Header, u64), Problem> {
        self.go(position)?;
        let header = read_header(&mut self.file)?.ok_or(Problem::Damaged)?;
        Ok((header, position + header.length))
    }

    pub fn data_at(&mut self, position: u64, size: u64) -> Result<Vec<u8>, Problem> {
        if size > MAX_IN_MEMORY {
            return Err(Problem::Unsupported("oversized element"));
        }
        self.go(position)?;
        let mut data = Vec::new();
        self.file.by_ref().take(size).read_to_end(&mut data)?;
        if data.len() as u64 != size {
            return Err(Problem::Damaged);
        }
        Ok(data)
    }

    pub fn go(&mut self, position: u64) -> Result<(), Problem> {
        let now = self.file.stream_position()?;
        match (i64::try_from(position), i64::try_from(now)) {
            // Garde le tampon quand la cible s'y trouve déjà.
            (Ok(position), Ok(now)) => self.file.seek_relative(position - now)?,
            _ => {
                self.file.seek(SeekFrom::Start(position))?;
            }
        }
        Ok(())
    }
}

/// Lit seulement les en-têtes : quelques kilo-octets, même pour un gros film.
pub fn content(path: &Path) -> Result<Option<VideoContent>, Problem> {
    let Some(mut segment) = Segment::open(path)? else {
        return Ok(None);
    };
    let mut content = VideoContent::default();
    let mut tracks = None;
    let mut elsewhere = None;
    let mut tagged = false;
    let mut position = segment.start;
    while position < segment.end {
        let (header, data) = segment.header_at(position)?;
        // Les métadonnées qui suivent les images se trouvent par le sommaire.
        if header.id == id::CLUSTER && tracks.is_some() {
            break;
        }
        let size = header.size.ok_or(Problem::UnknownSize)?;
        match header.id {
            id::TRACKS => tracks = Some(parse_tracks(&segment.data_at(data, size)?)?),
            id::INFO => content.tags.title = parse_title(&segment.data_at(data, size)?)?,
            id::TAGS => {
                tagged = true;
                parse_tags(&segment.data_at(data, size)?, &mut content.tags)?;
            }
            id::SEEK_HEAD => {
                let place = find_tags(&segment.data_at(data, size)?)?;
                elsewhere = elsewhere.or(place);
            }
            _ => {}
        }
        position = data + size;
    }
    // Un sommaire faux ou absent n'empêche pas de lire les pistes : les
    // métadonnées passent alors pour manquantes.
    let place = elsewhere.and_then(|p| segment.start.checked_add(p));
    if let Some(place) = place.filter(|p| !tagged && *p < segment.end)
        && let Ok((header, data)) = segment.header_at(place)
        && let (id::TAGS, Some(size)) = (header.id, header.size)
        && let Ok(data) = segment.data_at(data, size)
    {
        let mut tags = content.tags.clone();
        if parse_tags(&data, &mut tags).is_ok() {
            content.tags = tags;
        }
    }
    content.tracks = tracks.ok_or(Problem::Damaged)?;
    Ok(Some(content))
}

/// Position des métadonnées d'après le sommaire.
fn find_tags(data: &[u8]) -> Result<Option<u64>, Problem> {
    for entry in children(data) {
        let entry = entry?;
        if entry.id != id::SEEK {
            continue;
        }
        let (mut wanted, mut position) = (0, None);
        for element in children(entry.data) {
            let element = element?;
            match element.id {
                id::SEEK_ID => wanted = element.uint()?,
                id::SEEK_POSITION => position = Some(element.uint()?),
                _ => {}
            }
        }
        if wanted == u64::from(id::TAGS) {
            return Ok(position);
        }
    }
    Ok(None)
}

pub fn parse_title(info: &[u8]) -> Result<Option<String>, Problem> {
    for element in children(info) {
        let element = element?;
        if element.id == id::TITLE {
            return Ok(Some(element.text()).filter(|t| !t.is_empty()));
        }
    }
    Ok(None)
}

/// Étiquettes que Klap sait remplir, hors celles d'une piste ou d'un chapitre.
pub fn parse_tags(data: &[u8], tags: &mut VideoTags) -> Result<(), Problem> {
    for tag in children(data) {
        let tag = tag?;
        if tag.id != id::TAG {
            continue;
        }
        let Some(level) = tag_level(tag.data)? else {
            continue;
        };
        for element in children(tag.data) {
            let element = element?;
            if element.id == id::SIMPLE_TAG {
                let (name, value) = simple_tag(element.data)?;
                if VideoTags::is_managed(&name) {
                    tags.values.entry((level, name)).or_insert(value);
                }
            }
        }
    }
    Ok(())
}

/// Niveau d'une étiquette qui décrit toute la vidéo ; `None` pour les autres.
pub fn tag_level(tag: &[u8]) -> Result<Option<u64>, Problem> {
    let mut level = WORK_LEVEL;
    for element in children(tag) {
        let element = element?;
        if element.id != id::TARGETS {
            continue;
        }
        for target in children(element.data) {
            let target = target?;
            match target.id {
                id::TAG_LEVEL => level = target.uint()?,
                // Zéro désigne toute la vidéo.
                id::TAG_TRACK_UID
                | id::TAG_EDITION_UID
                | id::TAG_CHAPTER_UID
                | id::TAG_ATTACHMENT_UID
                    if target.uint()? != 0 =>
                {
                    return Ok(None);
                }
                _ => {}
            }
        }
    }
    Ok(Some(level))
}

/// Nom et valeur d'une étiquette.
pub fn simple_tag(data: &[u8]) -> Result<(String, String), Problem> {
    let (mut name, mut value) = (String::new(), String::new());
    for element in children(data) {
        let element = element?;
        match element.id {
            id::TAG_NAME => name = element.text(),
            id::TAG_STRING => value = element.text(),
            _ => {}
        }
    }
    Ok((name, value))
}

pub fn parse_tracks(data: &[u8]) -> Result<Vec<Track>, Problem> {
    let mut tracks = Vec::new();
    for entry in children(data) {
        let entry = entry?;
        if entry.id == id::TRACK
            && let Some(track) = parse_track(entry.data)?
        {
            tracks.push(track);
        }
    }
    Ok(tracks)
}

/// `None` pour une piste qui n'est ni audio ni sous-titres.
fn parse_track(data: &[u8]) -> Result<Option<Track>, Problem> {
    let mut kind = None;
    let mut codec = String::new();
    let mut bcp47 = None;
    // Valeurs que la norme donne aux éléments absents.
    let mut language = "eng".to_owned();
    let mut track = Track {
        number: 0,
        kind: TrackKind::Audio,
        codec: String::new(),
        language: Language::new(""),
        title: None,
        default: true,
        forced: false,
        hearing_impaired: false,
        visual_impaired: false,
        commentary: false,
        channels: None,
    };
    for element in children(data) {
        let element = element?;
        let flag = || element.uint().map(|n| n != 0);
        match element.id {
            id::TRACK_NUMBER => track.number = element.uint()?,
            id::TRACK_TYPE => {
                kind = match element.uint()? {
                    2 => Some(TrackKind::Audio),
                    17 => Some(TrackKind::Subtitle),
                    _ => return Ok(None),
                };
            }
            id::CODEC => codec = element.text(),
            id::LANGUAGE => language = element.text(),
            id::LANGUAGE_BCP47 => bcp47 = Some(element.text()),
            id::NAME => track.title = Some(element.text()).filter(|t| !t.is_empty()),
            id::FLAG_DEFAULT => track.default = flag()?,
            id::FLAG_FORCED => track.forced = flag()?,
            id::FLAG_HEARING => track.hearing_impaired = flag()?,
            id::FLAG_VISUAL => track.visual_impaired = flag()?,
            id::FLAG_COMMENTARY => track.commentary = flag()?,
            id::AUDIO => {
                for detail in children(element.data) {
                    let detail = detail?;
                    if detail.id == id::CHANNELS {
                        track.channels = Some(detail.uint()?);
                    }
                }
            }
            _ => {}
        }
    }
    let Some(kind) = kind else {
        return Err(Problem::Damaged);
    };
    if track.number == 0 {
        return Err(Problem::Damaged);
    }
    track.kind = kind;
    track.codec = codec_name(&codec);
    track.language = Language::new(&bcp47.unwrap_or(language));
    Ok(Some(track))
}

fn codec_name(codec: &str) -> String {
    const KNOWN: [(&str, &str); 21] = [
        ("A_AAC", "AAC"),
        ("A_EAC3", "E-AC-3"),
        ("A_AC3", "AC-3"),
        ("A_AC4", "AC-4"),
        ("A_DTS", "DTS"),
        ("A_TRUEHD", "TrueHD"),
        ("A_MLP", "MLP"),
        ("A_FLAC", "FLAC"),
        ("A_OPUS", "Opus"),
        ("A_VORBIS", "Vorbis"),
        ("A_MPEG/L3", "MP3"),
        ("A_MPEG/L2", "MP2"),
        ("A_PCM", "PCM"),
        ("A_ALAC", "ALAC"),
        ("S_TEXT/UTF8", "SRT"),
        ("S_TEXT/ASS", "ASS"),
        ("S_TEXT/SSA", "SSA"),
        ("S_TEXT/WEBVTT", "WebVTT"),
        ("S_HDMV/PGS", "PGS"),
        ("S_HDMV/TEXTST", "TextST"),
        ("S_VOBSUB", "VobSub"),
    ];
    let known = KNOWN.iter().find(|(prefix, _)| codec.starts_with(prefix));
    match known {
        Some((_, name)) => (*name).to_owned(),
        None => codec.split_once('_').map_or(codec, |(_, n)| n).to_owned(),
    }
}
