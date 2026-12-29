//! Photos that look alike, found by their similarity hashes. A group is what one photo looks
//! like, and not everything that its neighbours look like, so that a long row of small steps
//! does not end with two photos that have nothing in common.
use std::collections::{HashMap, HashSet};

/// So many bits may differ. The same photo in another size or format differs in 0 to 4.
const PHASH: u32 = 4;
const DHASH: u32 = 6;
/// One more than [`PHASH`]: of two hashes within it, at least one part is equal.
const PARTS: u32 = PHASH + 1;
const PART_BITS: u32 = 64_u32.div_ceil(PARTS);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub photo: i64,
    pub phash: u64,
    pub dhash: u64,
    /// How the hashes were made. Only those of one way can be compared.
    pub made: i32,
}
impl Look {
    fn like(&self, other: &Self) -> bool {
        self.made == other.made
            && (self.phash ^ other.phash).count_ones() <= PHASH
            && (self.dhash ^ other.dhash).count_ones() <= DHASH
    }
    fn parts(&self) -> impl Iterator<Item = (u32, u64)> + '_ {
        (0..PARTS).map(|part| {
            let low = self.phash >> (part * PART_BITS);
            (part, low & ((1 << PART_BITS) - 1))
        })
    }
}

/// Groups of two and more, each photo in one of them at most. The newest photo of a group is
/// its first one, and the newest group comes first. `apart`: pairs that the owner or an edit
/// explains, in any order.
pub fn groups(mut looks: Vec<Look>, apart: &HashSet<(i64, i64)>) -> Vec<Vec<i64>> {
    looks.sort_unstable_by_key(|look| std::cmp::Reverse(look.photo));
    let mut drawers: HashMap<(u32, u64), Vec<u32>> = HashMap::new();
    for (at, look) in (0_u32..).zip(&looks) {
        for part in look.parts() {
            drawers.entry(part).or_default().push(at);
        }
    }
    let known =
        |one: i64, other: i64| apart.contains(&(one, other)) || apart.contains(&(other, one));
    let mut taken = vec![false; looks.len()];
    let mut found = Vec::new();
    for at in 0..looks.len() {
        if taken[at] {
            continue;
        }
        let first = looks[at];
        let mut group = Vec::new();
        for part in first.parts() {
            let Some(drawer) = drawers.get_mut(&part) else {
                continue;
            };
            // What has a group is not looked at again, or many equal photos would take long.
            drawer.retain(|&other| !taken[other as usize]);
            for &other in drawer.iter() {
                let look = looks[other as usize];
                if other as usize > at && first.like(&look) && !known(first.photo, look.photo) {
                    group.push(other);
                }
            }
        }
        group.sort_unstable();
        group.dedup();
        if group.is_empty() {
            continue;
        }
        taken[at] = true;
        for &other in &group {
            taken[other as usize] = true;
        }
        let rest = group.iter().map(|&other| looks[other as usize].photo);
        found.push(std::iter::once(first.photo).chain(rest).collect());
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(photo: i64, phash: u64, dhash: u64) -> Look {
        Look {
            photo,
            phash,
            dhash,
            made: 1,
        }
    }
    /// Numbers without a pattern, the same ones each time.
    fn noise(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    #[test]
    fn photos_are_alike_by_both_hashes_of_one_kind() {
        let base = 0x0123_4567_89ab_cdef;
        let other_kind = Look {
            made: 2,
            ..look(5, base, base)
        };
        let found = groups(
            vec![
                look(1, base, base),
                look(2, base ^ 0b1111, base ^ 0b11_1111),
                look(3, base ^ 0b1_1111, base),
                look(4, base, base ^ 0b111_1111),
                other_kind,
                look(6, base, base),
            ],
            &HashSet::new(),
        );
        assert_eq!(found, [vec![6, 2, 1]]);
    }

    #[test]
    fn a_pair_that_is_explained_makes_no_group() {
        let same = |photo| look(photo, 7, 7);
        let all = || vec![same(1), same(2), same(3)];
        let apart = |pairs: &[(i64, i64)]| pairs.iter().copied().collect::<HashSet<_>>();
        assert_eq!(groups(all(), &apart(&[(3, 1)])), [vec![3, 2]]);
        let every = apart(&[(2, 1), (3, 1), (3, 2)]);
        assert!(groups(all(), &every).is_empty());
        // A new one asks again, and does not join what was told apart.
        let mut four = all();
        four.push(same(4));
        assert_eq!(groups(four, &every), [vec![4, 3, 2, 1]]);
    }

    #[test]
    fn nothing_alike_is_missed_and_many_equal_photos_do_not_take_long() {
        let mut seed = 0x9e37_79b9_7f4a_7c15;
        let mut looks = Vec::new();
        for photo in 0..3_000 {
            looks.push(look(photo, noise(&mut seed), noise(&mut seed)));
        }
        for photo in 0..1_000 {
            let mut near = looks[photo as usize];
            for _ in 0..PHASH {
                near.phash ^= 1 << (noise(&mut seed) % 64);
            }
            looks.push(Look {
                photo: 10_000 + photo,
                ..near
            });
        }
        let found = groups(looks.clone(), &HashSet::new());
        assert_eq!(found.len(), 1_000);
        assert!(found.iter().all(|group| group[0] - 10_000 == group[1]));
        looks.extend((20_000..40_000).map(|photo| look(photo, 0, 0)));
        let found = groups(looks, &HashSet::new());
        assert_eq!((found.len(), found[0].len()), (1_001, 20_000));
    }
}
