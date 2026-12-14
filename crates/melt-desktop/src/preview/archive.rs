use super::{MAX_PREVIEW_BYTES, PreviewError, images};
use quick_xml::{Reader, events::Event};
use std::{
    collections::HashSet,
    io::{Read, Seek},
};

pub(super) const MAX_RELATIONSHIP_BYTES: usize = 1 << 20;
pub(super) const MAX_IMAGE_CANDIDATES: usize = 256;
const MAX_ARCHIVE_ENTRIES: usize = 100_000;

pub(super) fn open<R: Read + Seek>(reader: R) -> Result<zip::ZipArchive<R>, PreviewError> {
    let zip = zip::ZipArchive::new(reader).map_err(|_| PreviewError::InvalidModel)?;
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        return Err(PreviewError::TooLarge);
    }
    Ok(zip)
}

pub(super) fn read<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
    limit: usize,
) -> Result<Vec<u8>, PreviewError> {
    let name = package_path("", name)?;
    let index = find_index(zip, &name).ok_or(PreviewError::InvalidModel)?;
    read_index(zip, index, limit)
}

fn find_index<R: Read + Seek>(zip: &zip::ZipArchive<R>, name: &str) -> Option<usize> {
    zip.index_for_name(name).or_else(|| {
        zip.file_names().position(|candidate| {
            candidate.is_ok_and(|candidate| candidate.eq_ignore_ascii_case(name))
        })
    })
}

pub(super) fn read_index<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    index: usize,
    limit: usize,
) -> Result<Vec<u8>, PreviewError> {
    let entry = zip
        .by_index(index)
        .map_err(|_| PreviewError::InvalidModel)?;
    if entry.size() > limit as u64 {
        return Err(PreviewError::TooLarge);
    }
    let declared = entry.size() as usize;
    let mut bytes = Vec::with_capacity(declared);
    entry
        .take(declared as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| PreviewError::InvalidModel)?;
    if bytes.len() > declared {
        return Err(PreviewError::TooLarge);
    }
    Ok(bytes)
}

/// Charge declared output even when decompression/CRC validation fails.
pub(super) fn read_budgeted<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    index: usize,
    limit: usize,
    budget: &mut usize,
) -> Result<Vec<u8>, PreviewError> {
    let declared = zip
        .by_index(index)
        .map_err(|_| PreviewError::InvalidModel)?
        .size();
    if declared > limit.min(*budget) as u64 {
        return Err(PreviewError::TooLarge);
    }
    *budget -= declared as usize;
    read_index(zip, index, declared as usize)
}

/// Resolve package-relative references without ever accessing the filesystem.
pub(super) fn package_path(base: &str, target: &str) -> Result<String, PreviewError> {
    if target.contains([':', '\\', '\0', '?', '#']) {
        return Err(PreviewError::InvalidModel);
    }
    let mut parts: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        base.rsplit_once('/')
            .map_or(Vec::new(), |(dir, _)| dir.split('/').collect())
    };
    for part in target.trim_start_matches('/').split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or(PreviewError::InvalidModel)?;
            }
            part => parts.push(part),
        }
    }
    if parts.is_empty() {
        return Err(PreviewError::InvalidModel);
    }
    Ok(parts.join("/"))
}

pub(super) fn relationships(xml: &[u8], suffix: &str) -> Result<Vec<String>, PreviewError> {
    if xml.len() > MAX_RELATIONSHIP_BYTES {
        return Err(PreviewError::TooLarge);
    }
    let mut reader = Reader::from_reader(xml);
    let mut targets = Vec::new();
    loop {
        match reader
            .read_event()
            .map_err(|_| PreviewError::InvalidModel)?
        {
            Event::Start(tag) | Event::Empty(tag)
                if tag.local_name().as_ref() == "Relationship" =>
            {
                let mut kind = String::new();
                let mut target = None;
                let mut external = false;
                for attr in tag.attributes() {
                    let attr = attr.map_err(|_| PreviewError::InvalidModel)?;
                    let value = attr
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map_err(|_| PreviewError::InvalidModel)?;
                    match attr.key.local_name().as_ref() {
                        "Type" => kind = value.into_owned(),
                        "Target" => target = Some(value.into_owned()),
                        "TargetMode" => external = value.eq_ignore_ascii_case("External"),
                        _ => {}
                    }
                }
                if !external
                    && kind.to_ascii_lowercase().ends_with(suffix)
                    && let Some(target) = target
                {
                    targets.push(target);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(targets)
}

/// Rank of images outside the places slicers store previews.
const ELSEWHERE: u8 = 3;

/// The largest stored preview wins: the declared thumbnail is often a small
/// copy of an image the package also stores at full size. Ties keep the
/// earlier candidate (relationship targets, thumbnail-named images, plate 1,
/// then other `Metadata/` images), so plate 1 beats the other plates. Known
/// slicer helper masks are excluded, and images stored elsewhere are only a
/// last resort: a texture is not a better preview for being larger.
pub fn extract_3mf_thumbnail(reader: impl Read + Seek) -> Option<Vec<u8>> {
    let mut zip = open(reader).ok()?;
    let relationships = read(&mut zip, "_rels/.rels", MAX_RELATIONSHIP_BYTES)
        .ok()
        .and_then(|xml| relationships(&xml, "/thumbnail").ok())
        .unwrap_or_default();
    let mut candidates: Vec<(u8, usize)> = relationships
        .into_iter()
        .take(MAX_IMAGE_CANDIDATES)
        .filter_map(|name| {
            package_path("", &name)
                .ok()
                .and_then(|name| find_index(&zip, &name))
                .map(|index| (0, index))
        })
        .collect();
    let mut fallback: Vec<(u8, usize)> = zip
        .file_names()
        .enumerate()
        .filter_map(|(index, name)| name.ok().map(|name| (index, name)))
        .filter_map(|(index, name)| {
            let lower = name.to_ascii_lowercase();
            if ![".png", ".jpg", ".jpeg"]
                .iter()
                .any(|ext| lower.ends_with(ext))
                || ["pick", "_no_light", "top_"]
                    .iter()
                    .any(|mask| lower.contains(mask))
            {
                return None;
            }
            let rank = if lower.contains("thumbnail") {
                0
            } else if lower.contains("plate_1.") {
                1
            } else if lower.starts_with("metadata/") {
                2
            } else {
                ELSEWHERE
            };
            Some((rank, index))
        })
        .collect();
    fallback.sort_by_key(|(rank, _)| *rank);
    candidates.extend(fallback);
    // A declared thumbnail is also found by name; read it once.
    let mut seen = HashSet::new();
    let mut budget = 64 << 20;
    let mut best = None;
    let mut best_area = 0;
    for (rank, index) in candidates
        .into_iter()
        .filter(|(_, index)| seen.insert(*index))
        .take(MAX_IMAGE_CANDIDATES)
    {
        if rank == ELSEWHERE && best.is_some() {
            break;
        }
        let Ok(bytes) = read_budgeted(&mut zip, index, MAX_PREVIEW_BYTES, &mut budget) else {
            continue;
        };
        // The PNG header is enough to skip, undecoded, an image that cannot win.
        let area = images::png_area(&bytes);
        if area != 0 && area <= best_area {
            continue;
        }
        if let Ok(png) = images::normalize(&bytes) {
            let area = images::png_area(&png);
            if area > best_area {
                best = Some(png);
                best_area = area;
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    #[test]
    fn follows_relationships_and_skips_invalid_candidates() {
        let png = super::super::encode_png(&[20, 80, 120], (1, 1)).unwrap();
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in [
            ("Metadata/thumbnail.png", b"broken".as_slice()),
            ("custom/preview.png", png.as_slice()),
            ("_rels/.rels", br#"<Relationships><Relationship Type="http://example/thumbnail" Target="/custom/preview.png"/></Relationships>"#),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        let data = zip.finish().unwrap().into_inner();
        assert_eq!(extract_3mf_thumbnail(Cursor::new(data)), Some(png));
        assert!(package_path("3D/root.model", "../../outside").is_err());
        assert!(package_path("", "https://example/image.png").is_err());
        assert_eq!(
            package_path("3D/root.model", "Objects/part.model").unwrap(),
            "3D/Objects/part.model"
        );
    }

    #[test]
    fn keeps_the_largest_preview_image_and_the_earlier_one_on_ties() {
        let png = |shade: u8, side: usize| {
            super::super::encode_png(&vec![shade; side * side * 3], (side, side)).unwrap()
        };
        let extract = |entries: &[(&str, &[u8])]| {
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for (name, bytes) in entries {
                zip.start_file(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(bytes).unwrap();
            }
            extract_3mf_thumbnail(Cursor::new(zip.finish().unwrap().into_inner()))
        };
        let (small, plate_1, plate_2, large) = (png(1, 1), png(2, 2), png(3, 2), png(4, 3));
        // The declared thumbnail is a small copy of a larger stored image.
        assert_eq!(
            extract(&[
                ("_rels/.rels", br#"<Relationships><Relationship Type="http://example/thumbnail" Target="/Auxiliaries/.thumbnails/thumbnail_small.png"/></Relationships>"#),
                ("Auxiliaries/.thumbnails/thumbnail_small.png", &small),
                ("Metadata/plate_1.png", &plate_1),
            ]),
            Some(plate_1.clone())
        );
        // Equal sizes keep the earlier candidate, whatever the archive order.
        assert_eq!(
            extract(&[
                ("Metadata/plate_2.png", &plate_2),
                ("Metadata/plate_1.png", &plate_1),
            ]),
            Some(plate_1.clone())
        );
        // Helper masks and images stored elsewhere do not win by being larger.
        assert_eq!(
            extract(&[
                ("Metadata/pick_1.png", &large),
                ("Metadata/top_1.png", &large),
                ("Metadata/plate_no_light_1.png", &large),
                ("3D/Textures/wood.png", &large),
                ("Metadata/plate_1.png", &plate_1),
            ]),
            Some(plate_1.clone())
        );
        // A JPEG has no PNG header to compare, so it is decoded to be measured.
        let mut jpeg = Cursor::new(Vec::new());
        image::RgbImage::new(3, 3)
            .write_to(&mut jpeg, image::ImageFormat::Jpeg)
            .unwrap();
        let chosen = extract(&[
            ("Metadata/plate_1.png", &plate_1),
            ("Metadata/cover.jpg", jpeg.get_ref()),
        ])
        .unwrap();
        assert_eq!(images::png_area(&chosen), 9);
    }

    #[test]
    fn failed_crc_checks_still_consume_the_archive_budget() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("bad.png", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"eight123").unwrap();
        let mut bytes = zip.finish().unwrap().into_inner();
        let offset = open(Cursor::new(&bytes))
            .unwrap()
            .by_index(0)
            .unwrap()
            .data_start()
            .unwrap() as usize;
        bytes[offset] ^= 1;
        let mut zip = open(Cursor::new(bytes)).unwrap();
        let mut budget = 8;
        assert!(read_budgeted(&mut zip, 0, MAX_PREVIEW_BYTES, &mut budget).is_err());
        assert_eq!(budget, 0);
        assert!(matches!(
            read_budgeted(&mut zip, 0, MAX_PREVIEW_BYTES, &mut budget),
            Err(PreviewError::TooLarge)
        ));
    }
}
