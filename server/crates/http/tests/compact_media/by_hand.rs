//! The owner works on the NAS between the collections, with any photo and in any order.
use super::*;
use crate::{
    cuts::{cut_after, files, restarted},
    random::{Random, noise},
};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
};

const FOLDERS: [&str; 5] = [
    "Photos",
    "Photos/나들이",
    "Friends",
    "사진모음/Sample",
    "PHOTOS 2",
];
const NAMES: [&str; 6] = ["1", "가을", "Café", "Cafe\u{301}", "IMG_0001", "x y (2)"];

/// What the owner does to the files with these photos.
struct Owner {
    root: PathBuf,
    random: Random,
    photos: Vec<Vec<u8>>,
    done: Vec<String>,
    /// Another photo under the name of one that is just written is told as a damaged photo.
    swaps: bool,
}
impl Owner {
    /// Every file that holds one of the photos, and what it holds.
    fn held(&self) -> BTreeMap<String, usize> {
        let mut all = BTreeMap::new();
        files(&self.root, &self.root, &mut all);
        let sums = self.photos.iter();
        let sums: Vec<String> = sums
            .map(|photo| {
                muselens_media::base::bytes::hash_bytes(photo)
                    .unwrap()
                    .sha256
            })
            .collect();
        all.into_iter()
            .filter_map(|(path, sum)| Some((path, sums.iter().position(|known| *known == sum)?)))
            .collect()
    }
    fn acts(&mut self) {
        let there: Vec<String> = self.held().into_keys().collect();
        let Some(one) = self.random.pick(&there) else {
            return;
        };
        let file = |path: &str| self.root.join(path);
        let folder = FOLDERS[self.random.below(FOLDERS.len())];
        let new = format!("{folder}/{}.png", NAMES[self.random.below(NAMES.len())]);
        let free = !file(&new).exists();
        std::fs::create_dir_all(file(folder)).unwrap();
        let what = match self.random.below(6) {
            0 | 1 => {
                std::fs::remove_file(file(&one)).unwrap();
                format!("deletes {one}")
            }
            2 | 3 if free => {
                std::fs::rename(file(&one), file(&new)).unwrap();
                format!("moves {one} to {new}")
            }
            4 if free => {
                std::fs::copy(file(&one), file(&new)).unwrap();
                format!("copies {one} to {new}")
            }
            5 if self.swaps => {
                let other = self.random.pick(&there).unwrap();
                let aside = file("aside.png");
                std::fs::rename(file(&one), &aside).unwrap();
                if one != other {
                    std::fs::rename(file(&other), file(&one)).unwrap();
                }
                std::fs::rename(&aside, file(&other)).unwrap();
                format!("swaps {one} and {other}")
            }
            _ => return,
        };
        self.done.push(what);
    }
}

impl Nas {
    /// A collection in which the server dies again and again and the owner goes on working.
    /// What it says and opens does not matter here, only that the next one finds all right.
    async fn collect_in_a_storm(&mut self, posts: &[(&str, &[u8])], owner: &mut Owner) {
        let campaign = Uuid::new_v4();
        for _ in 0..2 {
            assert_eq!(self.ask(campaign).await.unwrap_err(), "claim_processing");
        }
        let steps = u32::try_from(owner.random.below(120)).unwrap();
        if cut_after(steps, self.checks.run(self.worker_id))
            .await
            .is_none()
        {
            owner.done.push(format!("the check is cut after {steps}"));
            self.worker = restarted(&self.h).await;
            owner.acts();
        }
        while self.checks.run(self.worker_id).await.unwrap() {}
        let job = Job {
            claim: self.ask(campaign).await.expect("The check ended"),
            report: Value::Null,
        };
        let codes: Vec<&str> = posts.iter().map(|(code, _)| *code).collect();
        self.h.discover(&self.client, &job.claim, &codes).await;
        for code in self.work(&job).await {
            let photo = posts.iter().find(|(known, _)| *known == code).unwrap().1;
            self.h.inspect(&self.client, &job.claim, &code).await;
            let descriptor = Harness::descriptor(&code, photo);
            let (receipt, descriptor, report) = self
                .h
                .analyze_descriptor(&self.client, &job.claim, descriptor, photo, Human)
                .await;
            self.works_in_a_storm(owner).await;
            let slide = Started {
                claim: job.claim.clone(),
                receipt,
                descriptor,
                report: report.report_id,
                payload: photo.to_vec(),
            };
            self.h.send(&self.client, &slide).await;
            self.works_in_a_storm(owner).await;
        }
        self.end(&job).await;
    }
    async fn works_in_a_storm(&mut self, owner: &mut Owner) {
        if owner.random.below(2) == 0 {
            owner.acts();
        }
        let steps = u32::try_from(owner.random.below(120)).unwrap();
        // Only once: a photo with which the server dies again and again is put aside.
        if cut_after(steps, self.worker.process_one()).await.is_none() {
            owner.done.push(format!("the server is cut after {steps}"));
            self.worker = restarted(&self.h).await;
            owner.acts();
        }
        self.h.drain(&mut self.worker).await;
        // What went away begins again after a moment.
        while sqlx::query("UPDATE library.processing_tasks SET not_before=clock_timestamp() WHERE state='retry_wait'")
            .execute(&self.h.pool)
            .await
            .unwrap()
            .rows_affected()
            > 0
        {
            self.h.drain(&mut self.worker).await;
        }
    }
}

pub(super) async fn whatever_the_owner_does_the_database_follows(nas: &mut Nas, seed: u64) {
    let codes: Vec<String> = (0..8).map(|photo| format!("HAND{seed}N{photo}")).collect();
    let photos: Vec<Vec<u8>> = (0..8).map(|photo| noise(seed, photo)).collect();
    // Only so many posts are opened again in one day.
    sqlx::query("UPDATE library.job_posts SET created_at=created_at-interval '1 day'")
        .execute(&nas.h.pool)
        .await
        .unwrap();
    let mut owner = Owner {
        root: nas.h.archive_root.clone(),
        random: Random(seed * 7919 + 1),
        photos: photos.clone(),
        done: Vec::new(),
        swaps: true,
    };
    // Instagram shows the newer posts later.
    for round in 0..8 {
        if round > 0 {
            for _ in 0..owner.random.below(5) {
                owner.acts();
            }
        }
        let seen = (round + 1).min(4) * 2;
        let posts: Vec<(&str, &[u8])> = codes
            .iter()
            .map(String::as_str)
            .zip(photos.iter().map(Vec::as_slice))
            .take(seen)
            .collect();
        if owner.random.below(2) == 0 {
            owner.done.push("collects in a storm".into());
            owner.swaps = false;
            nas.collect_in_a_storm(&posts, &mut owner).await;
            owner.swaps = true;
        }
        let before = owner.held();
        owner.done.push("collects".into());
        if owner.random.below(3) == 0 {
            nas.worker = nas.h.worker().with_moves(nas.h.archive());
            nas.worker.start().await.unwrap();
        }
        let (job, work) = nas.collect(&posts).await;
        let after = owner.held();
        let why = |what: &str| {
            format!(
                "seed {seed}: {what} after {:#?}\n{before:#?}\n{after:#?}\n{work:?} {}",
                owner.done, job.report
            )
        };
        let had: HashSet<usize> = before.values().copied().collect();
        for (photo, code) in codes.iter().enumerate().take(seen) {
            let copies = |files: &BTreeMap<String, usize>| {
                files.values().filter(|held| **held == photo).count()
            };
            assert_eq!(
                work.contains(code),
                !had.contains(&photo),
                "{}",
                why(&format!("{code} was opened or not"))
            );
            assert_eq!(
                copies(&after),
                copies(&before).max(1),
                "{}",
                why(&format!("copies of {code}"))
            );
        }
        // The second of two names that differ only in Unicode form or case is conflicting.
        let booked: Vec<(String, String)> = sqlx::query_as(
            "SELECT l.relative_path,p.sha256 FROM library.photo_locations l JOIN library.photos p ON p.id=l.file_id WHERE l.state IN ('retained','conflicting')",
        )
        .fetch_all(&nas.h.pool)
        .await
        .unwrap();
        let mut disk = BTreeMap::new();
        files(&owner.root, &owner.root, &mut disk);
        for (path, sum) in &booked {
            assert_eq!(
                disk.get(path),
                Some(sum),
                "{}",
                why(&format!("the database says {path}"))
            );
        }
        let rows = booked.len();
        let booked: HashSet<&String> = booked.iter().map(|(path, _)| path).collect();
        assert_eq!(booked.len(), rows, "{}", why("a file is recorded twice"));
        for path in after.keys().filter(|path| path.starts_with("Photos/")) {
            assert!(
                booked.contains(path),
                "{}",
                why(&format!("the database does not know {path}"))
            );
        }
    }
}
