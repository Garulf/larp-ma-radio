// SPDX-License-Identifier: GPL-3.0-or-later
use super::{DEFAULT, file_names, prepare};
use std::panic::catch_unwind;
use std::path::Path;
use std::sync::mpsc::{TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

pub struct Picture {
    pub name: String,
    pub cover: Option<Vec<u8>>,
}

pub struct Prepared {
    pub pixels: Option<Vec<u8>>,
    pub problem: Option<String>,
}

fn load(folder: &Path, picture: &Picture) -> Result<Option<Vec<u8>>, String> {
    let own = file_names(&picture.name)
        .into_iter()
        .find_map(|name| std::fs::read(folder.join(&name)).ok().map(|file| (name, file)));
    let (source, bytes) = match (&own, &picture.cover) {
        (Some((name, file)), _) => (name.as_str(), file),
        (None, Some(file)) => ("its cover", file),
        (None, None) => return Ok(None),
    };
    prepare(bytes).map(Some).map_err(|error| format!("{source}: {error}"))
}

fn finish(result: Result<Option<Vec<u8>>, String>) -> Prepared {
    let (pixels, problem) = match result {
        Ok(pixels) => (pixels, None),
        Err(error) => (None, Some(error)),
    };
    Prepared { pixels: pixels.or_else(|| prepare(DEFAULT).ok()), problem }
}

/// Only the caller yields to the game. Workers own their inputs even if the script never resumes.
pub fn lineup(folder: &Path, pictures: Vec<Picture>, wait: impl FnMut()) -> Vec<Prepared> {
    process(folder, pictures, load, wait)
}

fn process(
    folder: &Path,
    pictures: Vec<Picture>,
    load: fn(&Path, &Picture) -> Result<Option<Vec<u8>>, String>,
    mut wait: impl FnMut(),
) -> Vec<Prepared> {
    let count = pictures.len();
    let jobs = Arc::new(Mutex::new(pictures.into_iter().enumerate()));
    let folder = Arc::new(folder.to_owned());
    let (send, receive) = channel();
    if count == 0 {
        return Vec::new();
    }
    let next = move || {
        let job = jobs.lock().unwrap_or_else(PoisonError::into_inner).next();
        let Some((index, picture)) = job else { return false };
        let result = catch_unwind(|| load(&folder, &picture))
            .unwrap_or_else(|_| Err("could not prepare the picture".to_owned()));
        send.send((index, finish(result))).is_ok()
    };
    let run = next.clone();
    let start = move || {
        for _ in 1..count.min(4) {
            let job = run.clone();
            if thread::Builder::new().spawn(move || while job() {}).is_err() {
                break;
            }
        }
        while run() {}
    };
    if thread::Builder::new().spawn(start).is_err() {
        while next() {
            wait();
        }
    }
    drop(next);
    let mut results: Vec<_> = (0..count).map(|_| None).collect();
    let mut pending = count;
    while pending != 0 {
        match receive.try_recv() {
            Ok((index, picture)) => {
                results[index] = Some(picture);
                pending -= 1;
            }
            Err(TryRecvError::Empty) => wait(),
            Err(TryRecvError::Disconnected) => break,
        }
    }
    results
        .into_iter()
        .map(|picture| {
            picture.unwrap_or_else(|| finish(Err("could not prepare the picture".to_owned())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, RgbImage};
    use std::io::Cursor;

    #[test]
    fn own_files_covers_and_failures_keep_their_order_and_bytes() {
        let mut cover = Cursor::new(Vec::new());
        RgbImage::new(4, 4).write_to(&mut cover, ImageFormat::Png).unwrap();
        let cover = cover.into_inner();
        let pictures = vec![
            Picture { name: "station".into(), cover: Some(cover.clone()) },
            Picture { name: "broken".into(), cover: Some(vec![0]) },
            Picture { name: "album".into(), cover: Some(cover.clone()) },
            Picture { name: "missing".into(), cover: None },
        ];
        let results = lineup(Path::new("assets"), pictures, thread::yield_now);
        let default = prepare(DEFAULT).unwrap();
        assert_eq!(results.len(), 4);
        for i in [0, 1, 3] {
            assert!(results[i].pixels.as_ref() == Some(&default));
        }
        assert!(results[2].pixels == prepare(&cover).ok());
        assert_ne!(results[0].pixels, results[2].pixels);
        assert!(results[1].problem.as_ref().unwrap().starts_with("its cover: "));
        assert!(results[0].problem.is_none());
    }

    #[test]
    fn a_panicking_decoder_keeps_its_place_and_gets_the_default() {
        let pictures = (0..9).map(|n| Picture { name: n.to_string(), cover: None }).collect();
        let decode = |_: &Path, picture: &Picture| {
            assert_ne!(picture.name, "2");
            Ok(Some(picture.name.as_bytes().to_vec()))
        };
        let results = process(Path::new("."), pictures, decode, thread::yield_now);
        assert_eq!(results.len(), 9);
        for (i, result) in results.into_iter().enumerate() {
            if i == 2 {
                assert!(result.pixels == prepare(DEFAULT).ok());
                assert!(result.problem.is_some());
            } else {
                assert_eq!(result.pixels.unwrap(), i.to_string().as_bytes());
            }
        }
    }
}
