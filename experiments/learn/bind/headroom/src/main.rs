//! Count, on a development split, the next-word rows where the lexical incumbent's best proposal
//! is wrong and the word is already in the story. Reads only the training file.
use qlm_lexical::Model;
use std::collections::{HashMap, HashSet};
use std::{error::Error, path::Path, time::Instant};

/// A story in one to this many fit stories counts as rare; the binder calls a token recurring
/// once it is in two.
const RECURRING: usize = 2;
/// A word in at least this share of the fit stories is treated as a function word.
const COMMON_SHARE: f64 = 0.10;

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
    let mut frequency: HashMap<&str, usize> = HashMap::new();
    for s in stories {
        let unique: HashSet<&str> = words(s).into_iter().map(|(i, j)| &s[i..j]).collect();
        for w in unique {
            *frequency.entry(w).or_default() += 1;
        }
    }
    let common = (COMMON_SHARE * fit as f64) as usize;
    std::fs::create_dir(dir)?;
    let path = Path::new(dir).join("model.db");
    let pin = Model::build(&path, stories)?;
    let m = Model::open(&path, &pin)?;
    let start = Instant::now();
    let mut n: HashMap<&str, usize> = HashMap::new();
    let mut add = |k: &'static str, yes: bool| *n.entry(k).or_default() += yes as usize;
    for s in &dev {
        let b = s.as_bytes();
        let ranges = words(s);
        let text: Vec<&str> = ranges.iter().map(|&(i, j)| &s[i..j]).collect();
        for (k, &(i, _)) in ranges.iter().enumerate() {
            // A row is a word after exactly one space, as the proposals are defined.
            if k == 0 || i < 2 || b[i - 1] != b' ' || b[i - 2] == b' ' {
                add("skipped_not_after_one_space", true);
                continue;
            }
            let Ok(offers) = m.proposals(&s[..i - 1]) else {
                add("skipped_refused", true);
                continue;
            };
            let best = offers
                .iter()
                .max_by(|a, b| a.probability.total_cmp(&b.probability))
                .map(|p| p.form.as_str());
            let target = text[k];
            let right = best == Some(target);
            let earlier = text[..k].contains(&target);
            let stories_with = frequency.get(target).copied().unwrap_or(0);
            // The simplest binding: the word that followed the last earlier use of the word before.
            let copy = (0..k - 1).rev().find(|&j| text[j] == text[k - 1]).map(|j| text[j + 1]);
            add("rows", true);
            add("incumbent_right", right);
            add("incumbent_wrong", !right);
            add("no_proposal", best.is_none());
            add("wrong_and_target_in_shortlist", !right && offers.iter().any(|p| p.form == target));
            add("target_earlier_in_story", earlier);
            add("wrong_and_earlier", !right && earlier);
            add("wrong_and_earlier_not_common", !right && earlier && stories_with < common);
            add("wrong_and_earlier_not_recurring", !right && earlier && stories_with < RECURRING);
            add("wrong_and_not_recurring", !right && stories_with < RECURRING);
            add("copy_applies", copy.is_some());
            add("copy_right", copy == Some(target));
            add("copy_gain", copy == Some(target) && !right);
            add("copy_loss", copy.is_some() && copy != Some(target) && right);
            add("copy_both_wrong", copy.is_some() && copy != Some(target) && !right);
        }
    }
    let mut keys: Vec<_> = n.iter().collect();
    keys.sort();
    println!("{{\"pin\": \"{pin}\", \"fit_stories\": {fit}, \"dev_stories\": {}, \"common_from\": {common}, \"seconds\": {:.1},", dev.len(), start.elapsed().as_secs_f64());
    let body: Vec<String> = keys.iter().map(|(k, v)| format!(" \"{k}\": {v}")).collect();
    println!("{}}}", body.join(",\n"));
    Ok(())
}
