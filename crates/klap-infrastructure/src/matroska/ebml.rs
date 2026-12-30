//! Lecture et écriture des éléments EBML (RFC 8794), base du format Matroska.

use std::io::{self, Read};

use super::Problem;

/// En-tête d'un élément.
#[derive(Debug, Clone, Copy)]
pub struct Header {
    pub id: u32,
    /// Taille des données ; absente si l'élément est de taille inconnue.
    pub size: Option<u64>,
    /// Longueur de l'en-tête lui-même.
    pub length: u64,
}

/// `None` à la fin exacte du flux.
pub fn read_header(source: &mut impl Read) -> Result<Option<Header>, Problem> {
    let mut first = [0; 1];
    if source.read(&mut first)? == 0 {
        return Ok(None);
    }
    let (id, id_length) = finish_id(first[0], source)?;
    source.read_exact(&mut first)?;
    let (size, size_length) = finish_size(first[0], source)?;
    Ok(Some(Header {
        id,
        size,
        length: id_length + size_length,
    }))
}

fn finish_id(first: u8, source: &mut impl Read) -> Result<(u32, u64), Problem> {
    let length = first.leading_zeros() + 1;
    if length > 4 {
        return Err(Problem::Damaged);
    }
    let mut id = u32::from(first);
    for _ in 1..length {
        id = id << 8 | u32::from(read_byte(source)?);
    }
    Ok((id, u64::from(length)))
}

fn finish_size(first: u8, source: &mut impl Read) -> Result<(Option<u64>, u64), Problem> {
    let length = first.leading_zeros() + 1;
    if length > 8 {
        return Err(Problem::Damaged);
    }
    let mut size = u64::from(first) & ((1 << (8 - length)) - 1);
    for _ in 1..length {
        size = size << 8 | u64::from(read_byte(source)?);
    }
    let unknown = size == (1 << (7 * length)) - 1;
    Ok(((!unknown).then_some(size), u64::from(length)))
}

fn read_byte(source: &mut impl Read) -> io::Result<u8> {
    let mut byte = [0; 1];
    source.read_exact(&mut byte)?;
    Ok(byte[0])
}

/// Élément entier en mémoire.
#[derive(Debug, Clone, Copy)]
pub struct Element<'a> {
    pub id: u32,
    /// Position de l'en-tête dans les données du parent.
    pub position: usize,
    /// En-tête compris.
    pub raw: &'a [u8],
    pub data: &'a [u8],
}

impl Element<'_> {
    pub fn uint(&self) -> Result<u64, Problem> {
        if self.data.len() > 8 {
            return Err(Problem::Damaged);
        }
        Ok(self.data.iter().fold(0, |n, b| n << 8 | u64::from(*b)))
    }

    pub fn text(&self) -> String {
        let end = self.data.iter().position(|b| *b == 0);
        let data = &self.data[..end.unwrap_or(self.data.len())];
        String::from_utf8_lossy(data).trim().to_owned()
    }
}

/// Enfants directs d'un élément.
pub fn children(data: &[u8]) -> impl Iterator<Item = Result<Element<'_>, Problem>> {
    let mut position = 0;
    std::iter::from_fn(move || {
        if position >= data.len() {
            return None;
        }
        let result = child(data, position);
        position = match &result {
            Ok(element) => position + element.raw.len(),
            Err(_) => data.len(),
        };
        Some(result)
    })
}

fn child(data: &[u8], position: usize) -> Result<Element<'_>, Problem> {
    let mut rest = &data[position..];
    let header = read_header(&mut rest)?.ok_or(Problem::Damaged)?;
    let size = header.size.ok_or(Problem::UnknownSize)?;
    let size = usize::try_from(size).map_err(|_| Problem::Damaged)?;
    let content = rest.get(..size).ok_or(Problem::Damaged)?;
    let length = data.len() - position - rest.len() + size;
    Ok(Element {
        id: header.id,
        position,
        raw: &data[position..position + length],
        data: content,
    })
}

/// Numéro de piste au début d'un bloc.
pub fn block_track(block: &[u8]) -> Result<u64, Problem> {
    let (first, mut rest) = block.split_first().ok_or(Problem::Damaged)?;
    finish_size(*first, &mut rest)?.0.ok_or(Problem::Damaged)
}

pub fn put_id(out: &mut Vec<u8>, id: u32) {
    let bytes = id.to_be_bytes();
    let skipped = bytes.iter().take_while(|b| **b == 0).count();
    out.extend_from_slice(&bytes[skipped..]);
}

/// Taille sur 8 octets, la seule que l'on puisse réserver sans la connaître.
pub fn long_size(size: u64) -> [u8; 8] {
    (size | 1 << 56).to_be_bytes()
}

pub fn put(out: &mut Vec<u8>, id: u32, data: &[u8]) {
    put_id(out, id);
    let size = data.len() as u64;
    // La valeur dont tous les bits valent 1 signifie « inconnue ».
    let length = (1..8).find(|n| size < (1 << (7 * n)) - 1).unwrap_or(8);
    let marked = size | 1 << (7 * length);
    out.extend_from_slice(&marked.to_be_bytes()[8 - length..]);
    out.extend_from_slice(data);
}

pub fn put_uint(out: &mut Vec<u8>, id: u32, value: u64) {
    let bytes = value.to_be_bytes();
    let skipped = bytes.iter().take_while(|b| **b == 0).count().min(7);
    put(out, id, &bytes[skipped..]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_what_it_reads() {
        for size in [0, 1, 126, 127, 128, 16_382, 16_383, 70_000] {
            let mut out = Vec::new();
            put(&mut out, 0x1654_AE6B, &vec![7; size]);
            put_uint(&mut out, 0xD7, 300);
            let found: Vec<_> = children(&out).map(Result::unwrap).collect();
            assert_eq!((found[0].id, found[0].data.len()), (0x1654_AE6B, size));
            assert_eq!((found[1].id, found[1].uint().unwrap()), (0xD7, 300));
        }
    }

    #[test]
    fn rejects_damaged_data() {
        assert!(children(&[0xD7, 0x85, 1]).next().unwrap().is_err());
        assert!(children(&[0x00, 0x81, 1]).next().unwrap().is_err());
        assert!(matches!(
            children(&[0xD7, 0xFF]).next().unwrap(),
            Err(Problem::UnknownSize)
        ));
        assert_eq!(block_track(&[0x40, 0x81, 0]).unwrap(), 129);
    }
}
