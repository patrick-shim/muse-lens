use super::*;

/// n new, c covered, p pinned and covered, P pinned and new, u and U pin unknown.
fn step(mode: ScanMode, posts: &str, ended: bool) -> NextStep {
    let codes: Vec<_> = (0..posts.len()).map(|n| n.to_string()).collect();
    let posts: Vec<_> = posts
        .chars()
        .zip(&codes)
        .map(|(kind, post_code)| LoadedPost {
            post_code,
            pin: match kind {
                'p' | 'P' => Pin::Pinned,
                'u' | 'U' => Pin::Unknown,
                _ => Pin::Unpinned,
            },
            covered: matches!(kind, 'c' | 'p' | 'u'),
        })
        .collect();
    next_step(mode, &posts, ended)
}
fn runs(parts: &[(char, usize)]) -> String {
    parts
        .iter()
        .map(|(c, n)| c.to_string().repeat(*n))
        .collect()
}

#[test]
fn every_sentence_of_the_stop_rule() {
    use NextStep::*;
    for (why, posts, expected) in [
        ("fewer than 24 loaded", runs(&[('c', 23)]), Scroll),
        (
            "24 loaded, all covered",
            runs(&[('c', 24)]),
            StopAtKnownPosts,
        ),
        (
            "last 12 covered",
            runs(&[('n', 12), ('c', 12)]),
            StopAtKnownPosts,
        ),
        ("only 11 covered", runs(&[('n', 13), ('c', 11)]), Scroll),
        (
            "one pin state is not known, even far above",
            runs(&[('u', 1), ('c', 30)]),
            Scroll,
        ),
        (
            "a new post inside the last 12",
            runs(&[('c', 20), ('n', 1), ('c', 11)]),
            Scroll,
        ),
        (
            "a new post directly before the last 12",
            runs(&[('c', 20), ('n', 1), ('c', 12)]),
            StopAtKnownPosts,
        ),
        (
            "pinned posts do not count",
            runs(&[('p', 3), ('n', 10), ('c', 11)]),
            Scroll,
        ),
        (
            "pinned covered posts between the 12 do no harm",
            runs(&[('n', 12), ('c', 6), ('p', 2), ('c', 6)]),
            StopAtKnownPosts,
        ),
        (
            "a pinned new post after the first of the 12",
            runs(&[('n', 12), ('c', 6), ('P', 1), ('c', 6)]),
            Scroll,
        ),
        (
            "a pinned new post at the top",
            runs(&[('P', 1), ('c', 24)]),
            StopAtKnownPosts,
        ),
        ("the last post is new", runs(&[('c', 30), ('n', 1)]), Scroll),
    ] {
        assert_eq!(step(ScanMode::NewPosts, &posts, false), expected, "{why}");
    }
}
#[test]
fn the_end_of_the_profile_always_stops() {
    for posts in ["", "n", "u", "cccc", &runs(&[('n', 100)])] {
        for mode in [ScanMode::NewPosts, ScanMode::Everything] {
            assert_eq!(step(mode, posts, true), NextStep::StopAtProfileEnd);
        }
    }
}
#[test]
fn a_complete_pass_does_not_stop_at_known_posts() {
    let known = runs(&[('c', 500)]);
    assert_eq!(step(ScanMode::Everything, &known, false), NextStep::Scroll);
}
#[test]
fn a_post_that_is_loaded_twice_counts_once() {
    let post = |post_code| LoadedPost {
        post_code,
        pin: Pin::Unpinned,
        covered: true,
    };
    let twice = [post("a"); 40];
    assert_eq!(
        next_step(ScanMode::NewPosts, &twice, false),
        NextStep::Scroll
    );
}

#[test]
fn a_post_after_the_cutoff_stays_new() {
    let mut covered = CoveredPosts::default();
    covered.close_scan(
        [("late", true), ("old", false)].map(|(post_code, after_cutoff)| SeenPost {
            post_code,
            after_cutoff,
        }),
    );
    assert!(covered.contains("old") && !covered.contains("late"));
}

struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % limit
    }
}
/// The profile histories of the design simulation, with pinned posts added: posts
/// arrive, some disappear, some are skipped and one scan in four is interrupted.
#[test]
fn random_histories_miss_no_post_and_do_not_scroll_to_the_end() {
    for per_load in [12, 24, 48] {
        let (mut closed, mut to_the_end) = (0, 0);
        for seed in 1..=400_u64 {
            let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let mut feed: Vec<usize> = (0..200 + random.below(400)).rev().collect();
            let mut newest = feed.len();
            let mut handled: HashSet<usize> = feed.iter().copied().collect();
            let mut covered = CoveredPosts::default();
            let codes: Vec<_> = feed.iter().map(usize::to_string).collect();
            covered.close_scan(codes.iter().map(|post_code| SeenPost {
                post_code,
                after_cutoff: false,
            }));
            for _ in 0..12 {
                for _ in 0..random.below(40) {
                    feed.insert(0, newest);
                    newest += 1;
                }
                for _ in 0..random.below(4) {
                    feed.remove(random.below(feed.len()));
                }
                // The owner of the profile pins up to three posts of any age.
                let pinned: Vec<_> = (0..random.below(4))
                    .map(|_| feed[random.below(feed.len())])
                    .collect::<HashSet<_>>()
                    .into_iter()
                    .collect();
                let shown: Vec<_> = pinned
                    .iter()
                    .chain(feed.iter().filter(|post| !pinned.contains(post)))
                    .copied()
                    .collect();
                let codes: Vec<_> = shown.iter().map(usize::to_string).collect();
                let posts: Vec<_> = codes
                    .iter()
                    .enumerate()
                    .map(|(at, post_code)| LoadedPost {
                        post_code,
                        pin: if at < pinned.len() {
                            Pin::Pinned
                        } else {
                            Pin::Unpinned
                        },
                        covered: covered.contains(post_code),
                    })
                    .collect();
                let mut loaded = 0;
                loop {
                    loaded = (loaded + per_load).min(posts.len());
                    let ended = loaded == posts.len();
                    if next_step(ScanMode::NewPosts, &posts[..loaded], ended) != NextStep::Scroll {
                        break;
                    }
                }
                // One scan in five belongs to a job that was resumed late.
                let cutoff = if random.below(5) == 0 {
                    newest - random.below(60).min(newest)
                } else {
                    newest
                };
                let fresh: Vec<_> = shown[..loaded]
                    .iter()
                    .filter(|post| !handled.contains(post) && **post < cutoff)
                    .copied()
                    .collect();
                if random.below(4) == 0 {
                    let done = random.below(fresh.len() + 1);
                    handled.extend(&fresh[..done]);
                    continue;
                }
                handled.extend(&fresh);
                covered.close_scan((0..loaded).map(|at| SeenPost {
                    post_code: &codes[at],
                    after_cutoff: shown[at] >= cutoff,
                }));
                closed += 1;
                to_the_end += usize::from(loaded == shown.len());
                let missed = shown
                    .iter()
                    .filter(|post| !handled.contains(post) && **post < cutoff)
                    .count();
                assert_eq!(missed, 0, "seed {seed}, {per_load} posts per load");
            }
        }
        assert!(closed > 3_000);
        // Interrupted scans in a row can put more new posts than one short profile
        // holds above the known ones, so this is a bound and not zero.
        assert!(to_the_end * 100 <= closed, "{to_the_end} of {closed}");
    }
}
