use std::{
    fs::File,
    io::{BufReader, Read as _, Seek as _, SeekFrom},
    path::Path,
};

use klap_domain::{Language, Track, TrackKind};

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
pub fn tracks(path: &Path) -> Result<Option<Vec<Track>>, Problem> {
    let Some(mut segment) = Segment::open(path)? else {
        return Ok(None);
    };
    let mut position = segment.start;
    while position < segment.end {
        let (header, data) = segment.header_at(position)?;
        let size = header.size.ok_or(Problem::UnknownSize)?;
        if header.id == id::TRACKS {
            return parse_tracks(&segment.data_at(data, size)?).map(Some);
        }
        position = data + size;
    }
    Err(Problem::Damaged)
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
