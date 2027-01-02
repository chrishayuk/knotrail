//! Count, on a development split, the next-word rows where a frame in the story picks out one
//! earlier word, and whether the lexical incumbent's best proposal is right there.
//! Reads only the training file.
//!
//! A row is a word that follows exactly one space. Words are runs of ASCII letters and
//! apostrophes, and sentence ends are ignored. Four kinds of frame are counted:
//!
//! * `exact2`, `exact3`: the two or three words before the row, which are together in at least
//!   two fit stories, stood earlier in this story.
//! * `slotted`: the words before the row, back to the second frame word, with every other word
//!   between them counted and not compared, stood earlier in this story. A frame word is one in
//!   at least `FRAME_SHARE` of the fit stories. This is the shape the guard asks for: frame words
//!   in order with the same number of values between.
//! * `taught`: a slotted frame that is also in at least two fit stories.
//! * `strict`: a taught frame each of whose frame words is in the story so far only in the
//!   earlier instance and at the row, as the binder asks of an anchor and the guard of its
//!   companions.
//!
//! A frame picks out a word when every earlier instance in the story is followed by the same one.
use qlm_lexical::Model;
use std::collections::{HashMap, HashSet};
use std::{error::Error, path::Path, time::Instant};

/// The binder calls a token recurring once it is in this many teaching episodes.
const RECURRING: usize = 2;
/// A word in at least this share of the fit stories is a frame word. Supplied.
const FRAME_SHARE: f64 = 0.10;
/// A slotted frame has this many frame words.
const FRAME_WORDS: usize = 2;
/// A slotted frame reaches back at most this many words, as the binder steps at most three
/// values from an anchor on either side.
const REACH: usize = 6;
const KINDS: [&str; 5] = ["exact2", "exact3", "slotted", "taught", "strict"];

fn unescape(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}
fn is_word(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'\''
}
/// Byte ranges of the words of a story.
fn words(s: &str) -> Vec<(usize, usize)> {
    let b = s.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        if is_word(b[i]) {
            let start = i;
            while i < b.len() && is_word(b[i]) {
                i += 1;
            }
            out.push((start, i));
        } else {
            i += 1;
        }
    }
    out
}
/// The slotted frame that ends just before word `k`: where it starts, if it has enough frame
/// words within reach.
fn slotted_start(text: &[&str], k: usize, frame: &HashSet<&str>) -> Option<usize> {
    let mut found = 0;
    for back in 1..=REACH.min(k) {
        if frame.contains(text[k - back]) {
            found += 1;
            if found == FRAME_WORDS {
                return Some(k - back);
            }
        }
    }
    None
}
/// Whether the words from `at` have the shape of the frame from `start` to `end`: the same frame
/// words in the same places, and other words wherever the frame has other words.
fn same_shape(text: &[&str], at: usize, start: usize, end: usize, frame: &HashSet<&str>) -> bool {
    (0..end - start).all(|i| {
        let (a, b) = (text[start + i], text[at + i]);
        match frame.contains(a) {
            true => a == b,
            false => !frame.contains(b),
        }
    })
}
/// A frame's shape as text, for counting it over the fit stories.
fn shape(text: &[&str], start: usize, end: usize, frame: &HashSet<&str>) -> String {
    let parts: Vec<&str> = text[start..end]
        .iter()
        .map(|w| if frame.contains(w) { w } else { "_" })
        .collect();
    parts.join(" ")
}
/// The one word that follows every earlier instance, if there is an instance and they agree.
fn picked<'t>(text: &[&'t str], earlier: &[usize], length: usize) -> Option<&'t str> {
    let first = text[*earlier.first()? + length];
    earlier
        .iter()
        .all(|&j| text[j + length] == first)
        .then_some(first)
}
/// Count how many stories hold each key.
fn story_counts<K: std::hash::Hash + Eq>(per_story: impl Iterator<Item = HashSet<K>>) -> HashMap<K, usize> {
    let mut counts = HashMap::new();
    for keys in per_story {
        for k in keys {
            *counts.entry(k).or_default() += 1;
        }
    }
    counts
}
fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [train, fit, scored, dir] = args.as_slice() else {
        return Err("use: TRAIN FIT_STORIES DEV_STORIES NEW_DIRECTORY".into());
    };
    let (fit, scored): (usize, usize) = (fit.parse()?, scored.parse()?);
    let all: Vec<String> = std::fs::read_to_string(train)?.lines().map(unescape).collect();
    let stories = &all[..fit];
    let seen: HashSet<&String> = stories.iter().collect();
    let mut taken = HashSet::new();
    let dev: Vec<&String> = all[fit..]
        .iter()
        .filter(|s| !seen.contains(s) && taken.insert(*s))
        .take(scored)
        .collect();
    let texts: Vec<Vec<&str>> = stories
        .iter()
        .map(|s| words(s).into_iter().map(|(i, j)| &s[i..j]).collect())
        .collect();
    let frequency = story_counts(texts.iter().map(|t| t.iter().copied().collect()));
    let floor = (FRAME_SHARE * fit as f64) as usize;
    let frame: HashSet<&str> = frequency.iter().filter(|(_, &n)| n >= floor).map(|(&w, _)| w).collect();
    let runs = |n: usize| story_counts(texts.iter().map(move |t| t.windows(n).map(|w| w.to_vec()).collect()));
    let (pairs, triples) = (runs(2), runs(3));
    let shapes = story_counts(texts.iter().map(|t| {
        (1..t.len())
            .filter_map(|k| slotted_start(t, k, &frame).map(|start| shape(t, start, k, &frame)))
            .collect()
    }));
    std::fs::create_dir(dir)?;
    let path = Path::new(dir).join("model.db");
    let pin = Model::build(&path, stories)?;
    let m = Model::open(&path, &pin)?;
    let start = Instant::now();
    let mut n: HashMap<String, usize> = HashMap::new();
    let mut add = |k: String, yes: bool| *n.entry(k).or_default() += yes as usize;
    let mut distinct_strict = HashSet::new();
    for s in &dev {
        let b = s.as_bytes();
        let ranges = words(s);
        let text: Vec<&str> = ranges.iter().map(|&(i, j)| &s[i..j]).collect();
        for (k, &(i, _)) in ranges.iter().enumerate() {
            if k == 0 || i < 2 || b[i - 1] != b' ' || b[i - 2] == b' ' {
                continue;
            }
            let Ok(offers) = m.proposals(&s[..i - 1]) else {
                add("skipped_refused".into(), true);
                continue;
            };
            let best = offers
                .iter()
                .max_by(|a, b| a.probability.total_cmp(&b.probability))
                .map(|p| p.form.as_str());
            let target = text[k];
            let right = best == Some(target);
            add("rows".into(), true);
            add("incumbent_right".into(), right);
            // Where each kind of frame stood earlier in the story, and how long it is.
            let mut found: Vec<Option<(Vec<usize>, usize)>> = vec![None; KINDS.len()];
            for (slot, length) in [(0, 2), (1, 3)] {
                let known = match length {
                    2 => k >= 2 && pairs.get(&text[k - 2..k]).is_some_and(|&c| c >= RECURRING),
                    _ => k >= 3 && triples.get(&text[k - 3..k]).is_some_and(|&c| c >= RECURRING),
                };
                if known {
                    let earlier = (0..k - length).filter(|&j| text[j..j + length] == text[k - length..k]).collect();
                    found[slot] = Some((earlier, length));
                }
            }
            if let Some(from) = slotted_start(&text, k, &frame) {
                let length = k - from;
                let earlier: Vec<usize> = (0..from.saturating_sub(length - 1))
                    .filter(|&j| j + length <= from && same_shape(&text, j, from, k, &frame))
                    .collect();
                found[2] = Some((earlier.clone(), length));
                if shapes.get(&shape(&text, from, k, &frame)).is_some_and(|&c| c >= RECURRING) {
                    found[3] = Some((earlier.clone(), length));
                    // Each frame word is in the story so far only in one earlier instance and here.
                    let once = earlier.len() == 1
                        && text[from..k].iter().filter(|w| frame.contains(*w)).all(|w| {
                            let uses = text[..k].iter().filter(|x| x == &w).count();
                            let here = text[from..k].iter().filter(|x| x == &w).count();
                            uses == 2 * here
                        });
                    if once {
                        found[4] = Some((earlier, length));
                        distinct_strict.insert(shape(&text, from, k, &frame));
                    }
                }
            }
            for (kind, entry) in KINDS.iter().zip(&found) {
                let Some((earlier, length)) = entry else { continue };
                add(format!("{kind}.frame_here"), true);
                add(format!("{kind}.stood_earlier"), !earlier.is_empty());
                let Some(word) = picked(&text, earlier, *length) else { continue };
                let hit = word == target;
                add(format!("{kind}.picks_one"), true);
                add(format!("{kind}.pick_right_incumbent_right"), hit && right);
                add(format!("{kind}.pick_right_incumbent_wrong"), hit && !right);
                add(format!("{kind}.pick_wrong_incumbent_right"), !hit && right);
                add(format!("{kind}.pick_wrong_incumbent_wrong"), !hit && !right);
                add(format!("{kind}.pick_is_frame_word"), frame.contains(word));
            }
        }
    }
    let mut keys: Vec<_> = n.iter().collect();
    keys.sort();
    println!(
        "{{\"pin\": \"{pin}\", \"fit_stories\": {fit}, \"dev_stories\": {}, \"frame_words\": {}, \"frame_word_from_stories\": {floor}, \"distinct_strict_frames\": {}, \"seconds\": {:.1},",
        dev.len(),
        frame.len(),
        distinct_strict.len(),
        start.elapsed().as_secs_f64()
    );
    let body: Vec<String> = keys.iter().map(|(k, v)| format!(" \"{k}\": {v}")).collect();
    println!("{}}}", body.join(",\n"));
    Ok(())
}
