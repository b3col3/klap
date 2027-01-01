use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, hash_map::DefaultHasher},
    fs::{self, File, FileTimes},
    hash::Hasher as _,
    io::{BufWriter, Seek as _, SeekFrom, Write as _},
    path::Path,
};

use klap_domain::{TrackEdit, VideoTags};

use super::{
    Problem,
    ebml::{Element, block_track, children, long_size, put, put_id, put_uint},
    id,
    read::{Segment, parse_tags, parse_title, parse_tracks, simple_tag, tag_level},
};

/// Longueur d'une entrée du sommaire écrite par [`seek_head`].
const SEEK_ENTRY: usize = 21;

/// Élément de premier niveau du fichier d'origine.
struct Part {
    id: u32,
    position: u64,
    data: u64,
    size: u64,
}

/// Emplacements d'un groupe d'images avant et après la copie.
struct Moved {
    /// Relatif au début du segment écrit.
    position: u64,
    /// Blocs gardés, dans l'ordre : ancienne et nouvelle position relatives.
    blocks: Vec<(u64, u64)>,
}

/// Empreinte de chaque piste : horodatage et contenu de tous ses blocs.
type Prints = BTreeMap<u64, DefaultHasher>;

pub fn copy(
    source: &Path,
    output: &Path,
    edit: &TrackEdit,
    tags: Option<&VideoTags>,
    progress: &dyn Fn(f32) -> bool,
) -> Result<(), Problem> {
    if fs::symlink_metadata(source)?.is_symlink() {
        return Err(Problem::Unsupported("symbolic link"));
    }
    let before = fs::metadata(source)?;
    let mut input = Segment::open(source)?.ok_or(Problem::Unsupported("not Matroska"))?;
    let parts = parts(&mut input, before.len())?;
    let removed = check_tracks(&mut input, &parts, edit)?;

    // La relecture compte pour moitié.
    #[allow(clippy::cast_precision_loss)]
    let step = |done: u64, base: f32| {
        if progress(base + 0.5 * (done as f32 / before.len() as f32).min(1.0)) {
            Ok(())
        } else {
            Err(Problem::Stopped)
        }
    };
    let expected = {
        let mut file = BufWriter::with_capacity(1 << 20, File::create(output)?);
        let change = Change {
            edit,
            tags,
            removed: &removed,
        };
        let expected = write_segment(&mut input, &parts, &change, &mut file, &|done| {
            step(done, 0.0)
        })?;
        let file = file.into_inner().map_err(|e| Problem::Io(e.into_error()))?;
        if let Ok(modified) = before.modified() {
            file.set_times(FileTimes::new().set_modified(modified))?;
        }
        file.sync_all()?;
        expected
    };
    // Des droits non transférables (FAT, partage réseau) ne bloquent pas.
    let _ = fs::set_permissions(output, before.permissions());

    verify(output, &expected, edit, tags, &|done| step(done, 0.5))?;

    let after = fs::metadata(source)?;
    if after.len() != before.len() || after.modified().ok() != before.modified().ok() {
        return Err(Problem::Changed);
    }
    Ok(())
}

/// Inventaire des éléments de premier niveau ; refuse un fichier inhabituel.
fn parts(input: &mut Segment, length: u64) -> Result<Vec<Part>, Problem> {
    if input.end != length {
        return Err(Problem::Damaged);
    }
    let mut parts = Vec::new();
    let mut position = input.start;
    while position < input.end {
        let (header, data) = input.header_at(position)?;
        let size = header.size.ok_or(Problem::UnknownSize)?;
        parts.push(Part {
            id: header.id,
            position,
            data,
            size,
        });
        position = data + size;
    }
    let count = |id| parts.iter().filter(|p| p.id == id).count();
    if position != input.end || count(id::TRACKS) != 1 || count(id::INFO) != 1 {
        return Err(Problem::Damaged);
    }
    Ok(parts)
}

/// Pistes retirées : leur identifiant sert à nettoyer les étiquettes.
struct Removed {
    uids: HashSet<u64>,
}

fn check_tracks(input: &mut Segment, parts: &[Part], edit: &TrackEdit) -> Result<Removed, Problem> {
    let part = parts.iter().find(|p| p.id == id::TRACKS);
    let part = part.ok_or(Problem::Damaged)?;
    let data = input.data_at(part.data, part.size)?;
    // Le choix a pu être fait sur une version précédente du fichier.
    let known: HashSet<u64> = parse_tracks(&data)?.iter().map(|t| t.number).collect();
    if !edit
        .remove
        .iter()
        .chain(edit.launch.keys())
        .all(|n| known.contains(n))
    {
        return Err(Problem::Changed);
    }
    let mut uids = HashSet::new();
    for entry in children(&data) {
        let entry = entry?;
        if entry.id != id::TRACK {
            continue;
        }
        let (mut number, mut uid) = (0, None);
        for element in children(entry.data) {
            let element = element?;
            match element.id {
                id::TRACK_NUMBER => number = element.uint()?,
                id::TRACK_UID => uid = Some(element.uint()?),
                id::TRACK_OPERATION | id::TRACK_OVERLAY => {
                    return Err(Problem::Unsupported("combined tracks"));
                }
                _ => {}
            }
        }
        if edit.remove.contains(&number) {
            uids.extend(uid);
        }
    }
    Ok(Removed { uids })
}

/// Ce qui distingue la copie de l'original.
struct Change<'a> {
    edit: &'a TrackEdit,
    tags: Option<&'a VideoTags>,
    removed: &'a Removed,
}

fn write_segment(
    input: &mut Segment,
    parts: &[Part],
    change: &Change<'_>,
    file: &mut BufWriter<File>,
    progress: &dyn Fn(u64) -> Result<(), Problem>,
) -> Result<Prints, Problem> {
    let edit = change.edit;
    let mut prints = Prints::new();
    file.write_all(&input.prologue)?;
    let mut head = Vec::new();
    put_id(&mut head, id::SEGMENT);
    let size_position = (input.prologue.len() + head.len()) as u64;
    head.extend_from_slice(&long_size(0));
    file.write_all(&head)?;

    // Le sommaire vient en tête, mais ses positions ne sont connues qu'à la
    // fin : on réserve sa place exacte.
    let start = size_position + 8;
    let listed = |part: u32| {
        matches!(
            part,
            id::INFO | id::TRACKS | id::CHAPTERS | id::ATTACHMENTS | id::TAGS
        )
    };
    let has_cues = parts.iter().any(|p| p.id == id::CUES);
    let new_tags = change
        .tags
        .filter(|_| !parts.iter().any(|p| p.id == id::TAGS));
    let entries = parts.iter().filter(|p| listed(p.id)).count()
        + usize::from(has_cues)
        + usize::from(new_tags.is_some());
    let mut index: Vec<(u32, u64)> = Vec::new();
    let mut written = seek_head(&[], entries).len() as u64;
    file.write_all(&vec![0; seek_head(&[], entries).len()])?;

    // Déjà dans le fichier : elles disent ce qu'il faut garder.
    let mut current = VideoTags::default();
    if change.tags.is_some() {
        for part in parts.iter().filter(|p| p.id == id::TAGS) {
            parse_tags(&input.data_at(part.data, part.size)?, &mut current)?;
        }
    }
    let replaced = change.tags.map(|tags| (tags, tags.contradicts(&current)));
    let mut missing = change.tags;

    let mut clusters: HashMap<u64, Moved> = HashMap::new();
    for part in parts {
        let mut out = Vec::new();
        match part.id {
            id::SEEK_HEAD | id::VOID | id::CRC | id::CUES => continue,
            id::CLUSTER => {
                progress(part.position)?;
                let data = input.data_at(part.data, part.size)?;
                let (content, blocks) = filter_cluster(&data, edit, &mut prints)?;
                if blocks.is_empty() {
                    continue;
                }
                put(&mut out, id::CLUSTER, &content);
                clusters.insert(
                    part.position - input.start,
                    Moved {
                        position: written,
                        blocks,
                    },
                );
            }
            id::TRACKS => {
                let data = input.data_at(part.data, part.size)?;
                put(&mut out, id::TRACKS, &filter_tracks(&data, edit)?);
            }
            id::TAGS => {
                let data = input.data_at(part.data, part.size)?;
                let mut content = filter_tags(&data, change.removed, replaced)?;
                if let Some(tags) = missing.take() {
                    put_tags(&mut content, tags);
                }
                put(&mut out, id::TAGS, &content);
            }
            id::INFO if change.tags.is_some() => {
                let data = input.data_at(part.data, part.size)?;
                let title = change.tags.and_then(|t| t.title.as_deref());
                put(&mut out, id::INFO, &replace_title(&data, title)?);
            }
            // Polices, chapitres, informations : recopiés à l'identique.
            _ => out = input.data_at(part.position, part.data - part.position + part.size)?,
        }
        if listed(part.id) {
            index.push((part.id, written));
        }
        file.write_all(&out)?;
        written += out.len() as u64;
    }

    if let Some(tags) = new_tags {
        let (mut content, mut out) = (Vec::new(), Vec::new());
        put_tags(&mut content, tags);
        put(&mut out, id::TAGS, &content);
        index.push((id::TAGS, written));
        file.write_all(&out)?;
        written += out.len() as u64;
    }

    let mut cues = Vec::new();
    for part in parts.iter().filter(|p| p.id == id::CUES) {
        let data = input.data_at(part.data, part.size)?;
        move_cues(&data, edit, &clusters, &mut cues)?;
    }
    if !cues.is_empty() {
        let mut out = Vec::new();
        put(&mut out, id::CUES, &cues);
        index.push((id::CUES, written));
        file.write_all(&out)?;
        written += out.len() as u64;
    }

    file.seek(SeekFrom::Start(size_position))?;
    file.write_all(&long_size(written))?;
    debug_assert_eq!(file.stream_position()?, start);
    file.write_all(&seek_head(&index, entries))?;
    file.flush()?;
    Ok(prints)
}

/// Sommaire de `entries` places, complété par un vide pour les places libres.
fn seek_head(index: &[(u32, u64)], entries: usize) -> Vec<u8> {
    let mut content = Vec::new();
    for &(id, position) in index {
        let mut seek = Vec::new();
        put(&mut seek, id::SEEK_ID, &id.to_be_bytes());
        put(&mut seek, id::SEEK_POSITION, &position.to_be_bytes());
        put(&mut content, id::SEEK, &seek);
    }
    debug_assert_eq!(content.len(), index.len() * SEEK_ENTRY);
    let missing = entries * SEEK_ENTRY - content.len();
    if missing > 0 {
        put_id(&mut content, id::VOID);
        let size = (missing - 9) as u64;
        content.extend_from_slice(&long_size(size));
        content.resize(entries * SEEK_ENTRY, 0);
    }
    let mut out = Vec::new();
    put_id(&mut out, id::SEEK_HEAD);
    out.extend_from_slice(&long_size(content.len() as u64));
    out.extend_from_slice(&content);
    out
}

/// Piste d'un bloc, simple ou groupé. `None` : ce n'est pas un bloc.
fn track_of(element: &Element<'_>) -> Result<Option<u64>, Problem> {
    match element.id {
        id::SIMPLE_BLOCK => block_track(element.data).map(Some),
        id::BLOCK_GROUP => {
            for inner in children(element.data) {
                let inner = inner?;
                if inner.id == id::BLOCK {
                    return block_track(inner.data).map(Some);
                }
            }
            Err(Problem::Damaged)
        }
        id::ENCRYPTED_BLOCK => Err(Problem::Unsupported("encrypted blocks")),
        _ => Ok(None),
    }
}

type Filtered = (Vec<u8>, Vec<(u64, u64)>);

fn filter_cluster(data: &[u8], edit: &TrackEdit, prints: &mut Prints) -> Result<Filtered, Problem> {
    let mut content = Vec::with_capacity(data.len());
    let mut blocks = Vec::new();
    let mut time = 0;
    for element in children(data) {
        let element = element?;
        match track_of(&element)? {
            Some(track) if edit.remove.contains(&track) => {}
            Some(track) => {
                print(prints, track, time, &element);
                blocks.push((element.position as u64, content.len() as u64));
                content.extend_from_slice(element.raw);
            }
            None => match element.id {
                // Facultatifs, et faux dès que les tailles changent.
                id::CRC | id::VOID | id::POSITION | id::PREVIOUS_SIZE | id::SILENT_TRACKS => {}
                other => {
                    if other == id::TIMESTAMP {
                        time = element.uint()?;
                    }
                    content.extend_from_slice(element.raw);
                }
            },
        }
    }
    Ok((content, blocks))
}

fn print(prints: &mut Prints, track: u64, time: u64, element: &Element<'_>) {
    let hasher = prints.entry(track).or_default();
    hasher.write_u64(time);
    hasher.write(element.data);
}

fn filter_tracks(data: &[u8], edit: &TrackEdit) -> Result<Vec<u8>, Problem> {
    let mut out = Vec::new();
    for entry in children(data) {
        let entry = entry?;
        if entry.id == id::CRC {
            continue;
        }
        if entry.id != id::TRACK {
            out.extend_from_slice(entry.raw);
            continue;
        }
        let mut number = 0;
        for element in children(entry.data) {
            let element = element?;
            if element.id == id::TRACK_NUMBER {
                number = element.uint()?;
            }
        }
        if edit.remove.contains(&number) {
            continue;
        }
        let Some(&launch) = edit.launch.get(&number) else {
            out.extend_from_slice(entry.raw);
            continue;
        };
        let mut content = Vec::new();
        for element in children(entry.data) {
            let element = element?;
            if !matches!(element.id, id::CRC | id::FLAG_DEFAULT) {
                content.extend_from_slice(element.raw);
            }
        }
        put_uint(&mut content, id::FLAG_DEFAULT, launch.into());
        put(&mut out, id::TRACK, &content);
    }
    Ok(out)
}

/// Informations générales, avec un nouveau titre s'il y en a un.
fn replace_title(info: &[u8], title: Option<&str>) -> Result<Vec<u8>, Problem> {
    let mut out = Vec::new();
    for element in children(info) {
        let element = element?;
        let old = element.id == id::TITLE && title.is_some();
        if element.id != id::CRC && !old {
            out.extend_from_slice(element.raw);
        }
    }
    if let Some(title) = title {
        put(&mut out, id::TITLE, title.as_bytes());
    }
    Ok(out)
}

/// Ajoute une étiquette par niveau : série, saison, épisode.
fn put_tags(out: &mut Vec<u8>, tags: &VideoTags) {
    let levels: BTreeSet<u64> = tags.values.keys().map(|(level, _)| *level).collect();
    for level in levels.into_iter().rev() {
        let (mut content, mut targets) = (Vec::new(), Vec::new());
        put_uint(&mut targets, id::TAG_LEVEL, level);
        put(&mut content, id::TARGETS, &targets);
        for ((_, name), value) in tags.values.iter().filter(|((l, _), _)| *l == level) {
            let mut simple = Vec::new();
            put(&mut simple, id::TAG_NAME, name.as_bytes());
            put(&mut simple, id::TAG_STRING, value.as_bytes());
            put(&mut content, id::SIMPLE_TAG, &simple);
        }
        put(out, id::TAG, &content);
    }
}

/// Étiquette générale sans les valeurs que Klap va écrire. `None` : il n'en
/// reste rien.
fn strip_tag(
    data: &[u8],
    level: u64,
    tags: &VideoTags,
    other_work: bool,
) -> Result<Option<Vec<u8>>, Problem> {
    let (mut content, mut useful) = (Vec::new(), false);
    for element in children(data) {
        let element = element?;
        if element.id == id::CRC {
            continue;
        }
        if element.id == id::SIMPLE_TAG {
            let (name, _) = simple_tag(element.data)?;
            let stale =
                tags.is_outdated(level, &name) || other_work && VideoTags::is_managed(&name);
            if stale || tags.values.contains_key(&(level, name)) {
                continue;
            }
            useful = true;
        }
        content.extend_from_slice(element.raw);
    }
    Ok(useful.then_some(content))
}

/// Retire les étiquettes qui ne décrivent que des pistes supprimées, et celles
/// que `replaced` remplace. Son booléen est vrai si elles parlaient d'une autre
/// œuvre.
fn filter_tags(
    data: &[u8],
    removed: &Removed,
    replaced: Option<(&VideoTags, bool)>,
) -> Result<Vec<u8>, Problem> {
    let mut out = Vec::new();
    for tag in children(data) {
        let tag = tag?;
        if tag.id == id::CRC {
            continue;
        }
        if tag.id != id::TAG {
            out.extend_from_slice(tag.raw);
            continue;
        }
        if let Some((tags, other_work)) = replaced
            && let Some(level) = tag_level(tag.data)?
        {
            if let Some(content) = strip_tag(tag.data, level, tags, other_work)? {
                put(&mut out, id::TAG, &content);
            }
            continue;
        }
        let (mut content, mut lost, mut left) = (Vec::new(), false, false);
        for element in children(tag.data) {
            let element = element?;
            match element.id {
                id::CRC => {}
                id::TARGETS => {
                    let mut targets = Vec::new();
                    for target in children(element.data) {
                        let target = target?;
                        if target.id == id::CRC {
                            continue;
                        }
                        if target.id == id::TAG_TRACK_UID {
                            if removed.uids.contains(&target.uint()?) {
                                lost = true;
                                continue;
                            }
                            left = true;
                        }
                        targets.extend_from_slice(target.raw);
                    }
                    put(&mut content, id::TARGETS, &targets);
                }
                _ => content.extend_from_slice(element.raw),
            }
        }
        if !lost {
            out.extend_from_slice(tag.raw);
        } else if left {
            put(&mut out, id::TAG, &content);
        }
    }
    Ok(out)
}

/// Index de déplacement dans la vidéo, aux nouvelles positions.
fn move_cues(
    data: &[u8],
    edit: &TrackEdit,
    clusters: &HashMap<u64, Moved>,
    out: &mut Vec<u8>,
) -> Result<(), Problem> {
    for point in children(data) {
        let point = point?;
        if point.id != id::CUE_POINT {
            continue;
        }
        let mut content = Vec::new();
        let mut useful = false;
        for element in children(point.data) {
            let element = element?;
            match element.id {
                id::CUE_TIME => content.extend_from_slice(element.raw),
                id::CUE_TRACK_POSITIONS => {
                    if let Some(moved) = move_cue(element.data, edit, clusters)? {
                        put(&mut content, id::CUE_TRACK_POSITIONS, &moved);
                        useful = true;
                    }
                }
                _ => {}
            }
        }
        if useful {
            put(out, id::CUE_POINT, &content);
        }
    }
    Ok(())
}

fn move_cue(
    data: &[u8],
    edit: &TrackEdit,
    clusters: &HashMap<u64, Moved>,
) -> Result<Option<Vec<u8>>, Problem> {
    let (mut track, mut cluster, mut relative, mut duration) = (None, None, None, None);
    for element in children(data) {
        let element = element?;
        match element.id {
            id::CUE_TRACK => track = Some(element.uint()?),
            id::CUE_CLUSTER_POSITION => cluster = Some(element.uint()?),
            id::CUE_RELATIVE_POSITION => relative = Some(element.uint()?),
            id::CUE_DURATION => duration = Some(element.uint()?),
            // Numéro de bloc, références : facultatifs et devenus faux.
            _ => {}
        }
    }
    let (Some(track), Some(cluster)) = (track, cluster) else {
        return Err(Problem::Damaged);
    };
    if edit.remove.contains(&track) {
        return Ok(None);
    }
    // Une entrée déjà fausse dans l'original n'aide personne.
    let Some(moved) = clusters.get(&cluster) else {
        return Ok(None);
    };
    let mut out = Vec::new();
    put_uint(&mut out, id::CUE_TRACK, track);
    put_uint(&mut out, id::CUE_CLUSTER_POSITION, moved.position);
    let relative = relative.and_then(|old| {
        let found = moved.blocks.binary_search_by_key(&old, |b| b.0);
        found.ok().map(|i| moved.blocks[i].1)
    });
    if let Some(relative) = relative {
        put_uint(&mut out, id::CUE_RELATIVE_POSITION, relative);
    }
    if let Some(duration) = duration {
        put_uint(&mut out, id::CUE_DURATION, duration);
    }
    Ok(Some(out))
}

/// Relit la copie depuis le disque et la compare à ce qui devait être écrit.
fn verify(
    output: &Path,
    expected: &Prints,
    edit: &TrackEdit,
    tags: Option<&VideoTags>,
    progress: &dyn Fn(u64) -> Result<(), Problem>,
) -> Result<(), Problem> {
    let length = fs::metadata(output)?.len();
    let mut copy = Segment::open(output)?.ok_or(Problem::Mismatch)?;
    let parts = parts(&mut copy, length)?;
    let places: HashMap<u64, u32> = parts
        .iter()
        .map(|p| (p.position - copy.start, p.id))
        .collect();
    let mut found = Prints::new();
    let mut written = VideoTags::default();
    for part in &parts {
        match part.id {
            id::INFO => written.title = parse_title(&copy.data_at(part.data, part.size)?)?,
            id::TAGS => parse_tags(&copy.data_at(part.data, part.size)?, &mut written)?,
            id::CLUSTER => {
                let data = copy.data_at(part.data, part.size)?;
                let mut time = 0;
                for element in children(&data) {
                    let element = element?;
                    if element.id == id::TIMESTAMP {
                        time = element.uint()?;
                    }
                    if let Some(track) = track_of(&element)? {
                        print(&mut found, track, time, &element);
                    }
                }
                progress(part.position)?;
            }
            id::TRACKS => {
                let tracks = parse_tracks(&copy.data_at(part.data, part.size)?)?;
                let as_wanted = tracks.iter().all(|t| {
                    let launch = edit.launch.get(&t.number);
                    !edit.remove.contains(&t.number) && launch.is_none_or(|l| *l == t.default)
                });
                if !as_wanted {
                    return Err(Problem::Mismatch);
                }
            }
            id::SEEK_HEAD | id::CUES => {
                let data = copy.data_at(part.data, part.size)?;
                check_positions(&data, &places)?;
            }
            _ => {}
        }
    }
    let described = tags.is_none_or(|tags| {
        let mut values = tags.values.iter();
        tags.title == written.title && values.all(|(k, v)| written.values.get(k) == Some(v))
    });
    if !described {
        return Err(Problem::Mismatch);
    }
    let same = found.len() == expected.len()
        && found
            .iter()
            .zip(expected)
            .all(|((a, x), (b, y))| a == b && x.finish() == y.finish());
    if same { Ok(()) } else { Err(Problem::Mismatch) }
}

/// Le sommaire et l'index doivent désigner de vrais éléments.
fn check_positions(data: &[u8], places: &HashMap<u64, u32>) -> Result<(), Problem> {
    for entry in children(data) {
        let entry = entry?;
        match entry.id {
            id::SEEK => {
                let (mut wanted, mut position) = (0, 0);
                for element in children(entry.data) {
                    let element = element?;
                    match element.id {
                        id::SEEK_ID => wanted = element.uint()?,
                        id::SEEK_POSITION => position = element.uint()?,
                        _ => {}
                    }
                }
                if places.get(&position).map(|id| u64::from(*id)) != Some(wanted) {
                    return Err(Problem::Mismatch);
                }
            }
            id::CUE_POINT => {
                for positions in children(entry.data) {
                    let positions = positions?;
                    if positions.id != id::CUE_TRACK_POSITIONS {
                        continue;
                    }
                    for element in children(positions.data) {
                        let element = element?;
                        if element.id == id::CUE_CLUSTER_POSITION
                            && places.get(&element.uint()?) != Some(&id::CLUSTER)
                        {
                            return Err(Problem::Mismatch);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}
