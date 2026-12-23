//! Writes H.264 pictures into an MP4 file.

/// Times are kept in microseconds, so every picture lasts exactly as long as it did.
const TICKS_PER_SECOND: u32 = 1_000_000;

/// One compressed picture.
pub(crate) struct Sample {
    /// Microseconds since any fixed moment.
    pub time: u64,
    /// Whether it can be decoded without the pictures before it.
    pub is_key: bool,
    /// The units of the picture, each one after its length in four bytes.
    pub data: Vec<u8>,
}

pub(crate) struct Video {
    pub width: u16,
    pub height: u16,
    pub sequence_parameters: Vec<u8>,
    pub picture_parameters: Vec<u8>,
    pub samples: Vec<Sample>,
}

/// Writes the pictures before `end`, the time at which the loop starts over. The last picture
/// stays until exactly then.
pub(crate) fn write(video: &Video, end: u64) -> Result<Vec<u8>, String> {
    let in_loop = video.samples.partition_point(|sample| sample.time < end);
    let samples = &video.samples[..in_loop];
    if samples.is_empty() {
        return Err("Captured video did not contain any frames before the loop boundary.".into());
    }
    let next_times = samples[1..].iter().map(|sample| sample.time).chain([end]);
    let durations = samples.iter().zip(next_times);
    let durations: Vec<u32> = durations
        .map(|(sample, next)| (next - sample.time) as u32)
        .collect();

    let header = |place_of_pictures: u32| {
        let mut file = Vec::new();
        atom(&mut file, b"ftyp", |file| {
            file.extend(b"isom");
            put32(file, 0x200);
            file.extend(b"isomiso2avc1mp41");
        });
        atom(&mut file, b"moov", |file| {
            movie(file, video, samples, &durations, place_of_pictures);
        });
        file
    };
    // The pictures follow the header and the size and name of their own atom. The header does not
    // get longer when it knows their place.
    let place_of_pictures = header(0).len() as u32 + 8;
    let mut file = header(place_of_pictures);
    atom(&mut file, b"mdat", |file| {
        for sample in samples {
            file.extend(&sample.data);
        }
    });
    Ok(file)
}

/// Writes everything a player has to know before the pictures.
fn movie(
    file: &mut Vec<u8>,
    video: &Video,
    samples: &[Sample],
    durations: &[u32],
    place_of_pictures: u32,
) {
    let duration = durations.iter().sum();
    let count = samples.len() as u32;
    full_atom(file, b"mvhd", 0, |file| {
        put32s(file, [0, 0, TICKS_PER_SECOND, duration]);
        put32(file, 0x0001_0000); // normal speed
        put32s(file, [0; 3]);
        unity_matrix(file);
        put32s(file, [0; 6]);
        put32(file, 2); // the next free track number
    });
    atom(file, b"trak", |file| {
        let enabled_and_shown = 3;
        full_atom(file, b"tkhd", enabled_and_shown, |file| {
            put32s(file, [0, 0, 1, 0, duration]);
            put32s(file, [0; 4]);
            unity_matrix(file);
            put32s(
                file,
                [u32::from(video.width) << 16, u32::from(video.height) << 16],
            );
        });
        atom(file, b"mdia", |file| {
            full_atom(file, b"mdhd", 0, |file| {
                put32s(file, [0, 0, TICKS_PER_SECOND, duration]);
                put16s(file, [0x55c4, 0]); // no language
            });
            full_atom(file, b"hdlr", 0, |file| {
                put32(file, 0);
                file.extend(b"vide");
                put32s(file, [0; 3]);
                file.extend(b"Video\0");
            });
            atom(file, b"minf", |file| {
                full_atom(file, b"vmhd", 1, |file| put16s(file, [0; 4]));
                atom(file, b"dinf", |file| {
                    full_atom(file, b"dref", 0, |file| {
                        put32(file, 1);
                        let in_this_file = 1;
                        full_atom(file, b"url ", in_this_file, |_| {});
                    });
                });
                atom(file, b"stbl", |file| {
                    full_atom(file, b"stsd", 0, |file| {
                        put32(file, 1);
                        description(file, video);
                    });
                    full_atom(file, b"stts", 0, |file| {
                        let runs: Vec<_> = durations.chunk_by(|a, b| a == b).collect();
                        put32(file, runs.len() as u32);
                        for run in runs {
                            put32s(file, [run.len() as u32, run[0]]);
                        }
                    });
                    full_atom(file, b"stss", 0, |file| {
                        let numbers = (1..).zip(samples).filter(|(_, sample)| sample.is_key);
                        let numbers: Vec<u32> = numbers.map(|(number, _)| number).collect();
                        put32(file, numbers.len() as u32);
                        put32s(file, numbers);
                    });
                    // All pictures lie in one piece.
                    full_atom(file, b"stsc", 0, |file| put32s(file, [1, 1, count, 1]));
                    full_atom(file, b"stsz", 0, |file| {
                        put32s(file, [0, count]);
                        put32s(file, samples.iter().map(|sample| sample.data.len() as u32));
                    });
                    full_atom(file, b"stco", 0, |file| {
                        put32s(file, [1, place_of_pictures])
                    });
                });
            });
        });
    });
}

fn description(file: &mut Vec<u8>, video: &Video) {
    let (sequence, picture) = (&video.sequence_parameters, &video.picture_parameters);
    atom(file, b"avc1", |file| {
        put16s(file, [0, 0, 0, 1]);
        put32s(file, [0; 4]);
        put16s(file, [video.width, video.height]);
        put32s(file, [0x0048_0000, 0x0048_0000, 0]); // 72 dots per inch
        put16s(file, [1]);
        file.extend([0; 32]);
        put16s(file, [24, 0xffff]);
        atom(file, b"avcC", |file| {
            file.push(1);
            file.extend(&sequence[1..4]); // profile, constraints, level
            file.push(0xff); // lengths of four bytes
            file.push(0xe1); // one unit of sequence parameters
            put16s(file, [sequence.len() as u16]);
            file.extend(sequence);
            file.push(1);
            put16s(file, [picture.len() as u16]);
            file.extend(picture);
            if matches!(sequence[1], 100 | 110 | 122) {
                file.extend([0xfd, 0xf8, 0xf8, 0]); // 4:2:0 with 8 bits
            }
        });
        atom(file, b"colr", |file| {
            file.extend(b"nclx");
            put16s(file, [1, 1, 1]); // BT.709
            file.push(0); // limited range
        });
    });
}

fn atom(file: &mut Vec<u8>, name: &[u8; 4], content: impl FnOnce(&mut Vec<u8>)) {
    let start = file.len();
    put32(file, 0);
    file.extend(name);
    content(file);
    let size = (file.len() - start) as u32;
    file[start..start + 4].copy_from_slice(&size.to_be_bytes());
}

/// An atom that starts with a version, always 0 here, and flags.
fn full_atom(file: &mut Vec<u8>, name: &[u8; 4], flags: u32, content: impl FnOnce(&mut Vec<u8>)) {
    atom(file, name, |file| {
        put32(file, flags);
        content(file);
    });
}

fn unity_matrix(file: &mut Vec<u8>) {
    put32s(
        file,
        [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000],
    );
}

fn put16s(file: &mut Vec<u8>, values: impl IntoIterator<Item = u16>) {
    file.extend(values.into_iter().flat_map(u16::to_be_bytes));
}

fn put32(file: &mut Vec<u8>, value: u32) {
    file.extend(value.to_be_bytes());
}

fn put32s(file: &mut Vec<u8>, values: impl IntoIterator<Item = u32>) {
    file.extend(values.into_iter().flat_map(u32::to_be_bytes));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(times: &[u64]) -> Video {
        let samples = (0u8..).zip(times).map(|(index, &time)| Sample {
            time,
            is_key: index % 3 == 0,
            data: vec![index; 10 + usize::from(index)],
        });
        Video {
            width: 450,
            height: 450,
            sequence_parameters: vec![0x67, 100, 0, 30, 1, 2, 3],
            picture_parameters: vec![0x68, 4, 5],
            samples: samples.collect(),
        }
    }

    /// The atoms in a part of a file with their names and contents.
    fn atoms(mut content: &[u8]) -> Vec<(String, &[u8])> {
        let mut atoms = Vec::new();
        while !content.is_empty() {
            let size = u32::from_be_bytes(content[..4].try_into().unwrap()) as usize;
            let (atom, rest) = content.split_at(size);
            atoms.push((String::from_utf8(atom[4..8].to_vec()).unwrap(), &atom[8..]));
            content = rest;
        }
        atoms
    }

    /// The numbers in a table of the pictures, without version and flags.
    fn table(file: &[u8], name: &str) -> Vec<u32> {
        let mut content = file;
        for name in ["moov", "trak", "mdia", "minf", "stbl", name] {
            content = atoms(content)
                .into_iter()
                .find(|(found, _)| found == name)
                .unwrap()
                .1;
        }
        let (numbers, _) = content[4..].as_chunks();
        numbers.iter().copied().map(u32::from_be_bytes).collect()
    }

    #[test]
    fn everything_a_player_needs_comes_before_the_pictures() {
        let video = video(&[500, 1_500, 2_500, 4_000, 5_000]);
        let file = write(&video, 5_250).unwrap();
        let names: Vec<String> = atoms(&file).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["ftyp", "moov", "mdat"]);
        assert_eq!(
            table(&file, "stts"),
            [4, 2, 1_000, 1, 1_500, 1, 1_000, 1, 250]
        );
        assert_eq!(table(&file, "stss"), [2, 1, 4]);
        assert_eq!(table(&file, "stsz"), [0, 5, 10, 11, 12, 13, 14]);
        assert_eq!(table(&file, "stsc"), [1, 1, 5, 1]);
        let [1, offset] = table(&file, "stco")[..] else {
            panic!("one piece")
        };
        let pictures: Vec<u8> = video
            .samples
            .iter()
            .flat_map(|sample| sample.data.clone())
            .collect();
        assert_eq!(file[offset as usize..], pictures);
    }

    #[test]
    fn pictures_after_the_loop_are_left_out() {
        let video = video(&[0, 1_000, 2_000, 3_000]);
        let file = write(&video, 2_000).unwrap();
        assert_eq!(table(&file, "stts"), [1, 2, 1_000]);
        assert_eq!(table(&file, "stsz"), [0, 2, 10, 11]);
        assert_eq!(atoms(&file)[2].1.len(), 21);
        let error = write(&video, 0).unwrap_err();
        assert_eq!(
            error,
            "Captured video did not contain any frames before the loop boundary."
        );
    }
}
