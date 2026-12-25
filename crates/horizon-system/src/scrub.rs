//! Takes out of text what could say who or where a player is, before it is kept to be sent:
//! the user folder's name in paths, the user name, e-mail and IP addresses, UUIDs (accounts),
//! and the terms the caller knows are private (world names, server addresses, account names).
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, OnceLock};

/// What replaces each kind of match.
pub const USER: &str = "<user>";
pub const EMAIL: &str = "<email>";
pub const IP: &str = "<ip>";
pub const UUID: &str = "<uuid>";
pub const PRIVATE: &str = "<private>";

/// Exact terms for O(1) deduplication: open-addressed slots holding `index + 1` into `terms`,
/// compared by the string itself so a hash collision still deduplicates exactly.
#[derive(Clone, Debug, Default)]
struct TermDedup {
    slots: Vec<u32>,
}

#[derive(Debug, Default)]
pub struct Scrubber {
    /// Exact terms to hide, in insertion order (ordered longest first when prepared).
    terms: Vec<String>,
    dedup: TermDedup,
    user: Option<String>,
    /// Longest-first order and multi-pattern matcher, built on the first scrub and reused.
    prepared: OnceLock<Arc<Prepared>>,
}

impl Clone for Scrubber {
    fn clone(&self) -> Self {
        let prepared = OnceLock::new();
        if let Some(cached) = self.prepared.get() {
            let _ = prepared.set(Arc::clone(cached));
        }
        Self {
            terms: self.terms.clone(),
            dedup: self.dedup.clone(),
            user: self.user.clone(),
            prepared,
        }
    }
}

impl Scrubber {
    /// A scrubber that also knows this machine's user name.
    pub fn new() -> Self {
        let user = ["USER", "USERNAME", "LOGNAME"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|u| u.trim().len() >= 3));
        Self {
            terms: Vec::new(),
            dedup: TermDedup::default(),
            user,
            prepared: OnceLock::new(),
        }
    }

    /// Without the machine's user name (tests).
    pub fn bare() -> Self {
        Self::default()
    }

    pub fn with_user(mut self, user: impl Into<String>) -> Self {
        self.user = Some(user.into()).filter(|u| u.trim().len() >= 3);
        self
    }

    /// Whether `term` is already hidden by this scrubber.
    pub fn knows(&self, term: &str) -> bool {
        if self.terms.is_empty() {
            return false;
        }
        let mask = self.dedup.slots.len() - 1;
        let mut pos = (hash_term(term) as usize) & mask;
        loop {
            let entry = self.dedup.slots[pos];
            if entry == 0 {
                return false;
            }
            if self.terms[(entry - 1) as usize] == term {
                return true;
            }
            pos = (pos + 1) & mask;
        }
    }

    /// Hides `term` wherever it appears. A term of 1 or 2 characters (the game accepts such
    /// player names) would blank out ordinary words, so it is hidden only as a whole word, in any
    /// case: not inside a longer run of letters, digits and `_`, the characters of a player name.
    pub fn term(mut self, term: impl Into<String>) -> Self {
        let term = term.into();
        if !term.trim().is_empty() && self.insert_term(term) {
            self.prepared = OnceLock::new();
        }
        self
    }

    /// Adds `term` if new, growing the lookup table at most geometrically.
    fn insert_term(&mut self, term: String) -> bool {
        if self.dedup.slots.is_empty() || (self.terms.len() + 1) * 10 >= self.dedup.slots.len() * 7
        {
            self.grow_dedup();
        }
        let hash = hash_term(&term);
        let mask = self.dedup.slots.len() - 1;
        let mut pos = (hash as usize) & mask;
        loop {
            let entry = self.dedup.slots[pos];
            if entry == 0 {
                let index = self.terms.len() as u32;
                self.terms.push(term);
                self.dedup.slots[pos] = index + 1;
                return true;
            }
            if self.terms[(entry - 1) as usize] == term {
                return false;
            }
            pos = (pos + 1) & mask;
        }
    }

    fn grow_dedup(&mut self) {
        let capacity = if self.dedup.slots.is_empty() {
            8
        } else {
            self.dedup.slots.len() * 2
        };
        let mut slots = vec![0u32; capacity];
        let mask = capacity - 1;
        for (index, term) in self.terms.iter().enumerate() {
            let mut pos = (hash_term(term) as usize) & mask;
            while slots[pos] != 0 {
                pos = (pos + 1) & mask;
            }
            slots[pos] = index as u32 + 1;
        }
        self.dedup.slots = slots;
    }

    fn prepared(&self) -> &Prepared {
        self.prepared
            .get_or_init(|| Arc::new(Prepared::build(&self.terms)))
    }

    pub fn scrub(&self, text: &str) -> String {
        // Emails go first: a term inside one would break it up and leave its local part.
        let mut out = Cow::Borrowed(text);
        out = apply(out, |s| replace_tokens(s, email_at));
        if !self.terms.is_empty() {
            let prepared = self.prepared();
            out = apply(out, |s| prepared.scrub_terms(s, &self.terms));
        }
        out = apply(out, user_folders);
        out = apply(out, |s| replace_tokens(s, ipv4_at));
        out = apply(out, |s| replace_tokens(s, ipv6_at));
        out = apply(out, |s| replace_tokens(s, uuid_at));
        if let Some(user) = &self.user {
            out = apply(out, |s| replace_word(s, user, USER));
        }
        out.into_owned()
    }
}

/// Applies a replacement only when there is a match, keeping the original when there is none.
fn apply<'a>(text: Cow<'a, str>, replace: impl FnOnce(&str) -> Option<String>) -> Cow<'a, str> {
    let changed = {
        let text: &str = &text;
        replace(text)
    };
    match changed {
        Some(text) => Cow::Owned(text),
        None => text,
    }
}

fn hash_term(term: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in term.as_bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let mut mixed = hash.wrapping_add(0x9e37_79b9_7f4a_7c15);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^ (mixed >> 31)
}

const NO_PATTERN: u32 = u32::MAX;

/// One term match found in the original text, with its priority: the index of the term in
/// longest-first, stable insertion order.
#[derive(Clone, Copy, Debug)]
struct Occurrence {
    priority: u32,
    start: usize,
    end: usize,
}

/// The longest-first order and matchers for a scrubber's terms. Built once and cached.
struct Prepared {
    /// Every term in longest-first, stable insertion order.
    order: Vec<u32>,
    /// True when the rare exact-sequential fallback is required.
    sequential: bool,
    long: Option<Automaton>,
    short1: Vec<bool>,
    short2: Vec<bool>,
    /// Short terms in longest-first, stable insertion order.
    short_indices: Vec<u32>,
}

impl fmt::Debug for Prepared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Prepared")
            .field("fallback", &self.sequential)
            .field(
                "long_patterns",
                &self.long.as_ref().map_or(0, |a| a.pat_chars.len()),
            )
            .field("short1", &self.short1.len())
            .field("short2", &self.short2.len())
            .field("short_indices", &self.short_indices.len())
            .finish()
    }
}

impl Prepared {
    fn build(terms: &[String]) -> Self {
        let mut order: Vec<u32> = (0..terms.len() as u32).collect();
        order.sort_by_key(|&index| std::cmp::Reverse(terms[index as usize].len()));

        // A whole-word term whose byte length is at least 3 could interleave with anywhere-matching
        // terms in the sorted order, and a term with `<` could match across an inserted label: run
        // the exact sequential passes for those rare cases.
        let fallback = order.iter().any(|&index| {
            let term = &terms[index as usize];
            if term.trim().len() < 3 {
                term.len() >= 3
            } else {
                term.as_bytes().contains(&b'<')
            }
        });
        if fallback {
            return Self {
                order,
                sequential: true,
                long: None,
                short1: Vec::new(),
                short2: Vec::new(),
                short_indices: Vec::new(),
            };
        }

        let mut builder = AutomatonBuilder::new();
        let mut short_indices = Vec::new();
        let mut short_pure = true;
        for &index in &order {
            let term = &terms[index as usize];
            if term.trim().len() >= 3 {
                builder.add_pattern(term);
            } else {
                short_indices.push(index);
                short_pure &= term.bytes().all(word_byte);
            }
        }
        let long = builder.has_patterns().then(|| builder.build());
        if !short_pure {
            return Self {
                order,
                sequential: false,
                long,
                short1: Vec::new(),
                short2: Vec::new(),
                short_indices,
            };
        }
        let mut short1 = Vec::new();
        let mut short2 = Vec::new();
        for &index in &short_indices {
            let bytes = terms[index as usize].as_bytes();
            if bytes.len() == 1 {
                if short1.is_empty() {
                    short1 = vec![false; 128];
                }
                short1[bytes[0].to_ascii_lowercase() as usize] = true;
            } else {
                if short2.is_empty() {
                    short2 = vec![false; 128 * 128];
                }
                let first = bytes[0].to_ascii_lowercase() as usize;
                let second = bytes[1].to_ascii_lowercase() as usize;
                short2[(first << 7) | second] = true;
            }
        }
        Self {
            order,
            sequential: false,
            long,
            short1,
            short2,
            short_indices,
        }
    }

    fn scrub_terms(&self, text: &str, terms: &[String]) -> Option<String> {
        if self.sequential {
            return scrub_in_order(text, terms, &self.order);
        }

        let long_out = match self.long.as_ref() {
            Some(automaton) => match scrub_long(text, automaton) {
                Ok(out) => out,
                Err(LongOverflow) => return scrub_in_order(text, terms, &self.order),
            },
            None => None,
        };
        if !self.short_indices.is_empty() {
            let source = long_out.as_deref().unwrap_or(text);
            let fast = !self.short1.is_empty() || !self.short2.is_empty();
            // The byte scanner only sees ASCII word bytes; non-ASCII input can still fold to a
            // short term (`K` -> `k`), so use the per-character matcher there.
            if !fast || !source.is_ascii() {
                let mut out = match long_out {
                    Some(out) => Cow::Owned(out),
                    None => Cow::Borrowed(text),
                };
                for &index in &self.short_indices {
                    let term = &terms[index as usize];
                    out = apply(out, |s| replace_word(s, term, PRIVATE));
                }
                return match out {
                    Cow::Owned(out) => Some(out),
                    Cow::Borrowed(_) => None,
                };
            }
            if let Some(short) = scrub_short(source, &self.short1, &self.short2) {
                return Some(short);
            }
        }
        long_out
    }
}

/// Applies terms in longest-first, stable insertion order, each pass seeing the previous
/// output. Used for the rare fallback cases and when a dense match set exceeds the bound.
fn scrub_in_order(text: &str, terms: &[String], order: &[u32]) -> Option<String> {
    let mut out = Cow::Borrowed(text);
    for &index in order {
        let term = &terms[index as usize];
        if term.trim().len() >= 3 {
            out = apply(out, |s| replace_any_case(s, term, PRIVATE));
        } else {
            out = apply(out, |s| replace_word(s, term, PRIVATE));
        }
    }
    match out {
        Cow::Owned(out) => Some(out),
        Cow::Borrowed(_) => None,
    }
}

/// Pending occurrences are bounded so a dense match set falls back to the sequential pass instead
/// of growing without limit and sorting millions of overlapping matches.
const MAX_OCCURRENCES: usize = 65_536;

/// More occurrences than [`MAX_OCCURRENCES`] were found; the caller should use the sequential pass.
struct LongOverflow;

/// Replaces all longer (anywhere-matching) terms in one pass, preserving the sequential
/// longest-first result: matches are selected by term priority, then left to right.
fn scrub_long(text: &str, automaton: &Automaton) -> Result<Option<String>, LongOverflow> {
    let Some(mut occurrences) = automaton.occurrences(text, MAX_OCCURRENCES) else {
        return Err(LongOverflow);
    };
    if occurrences.is_empty() {
        return Ok(None);
    }
    let labels = label_intervals(text);
    if !labels.is_empty() {
        occurrences.retain(|o| !overlaps_labels(&labels, o.start, o.end));
        if occurrences.is_empty() {
            return Ok(None);
        }
    }
    occurrences.sort_unstable_by_key(|o| (o.priority, o.start));
    let mut selected: BTreeMap<usize, usize> = BTreeMap::new();
    for occurrence in occurrences {
        if !overlaps_selected(&selected, occurrence.start, occurrence.end) {
            selected.insert(occurrence.start, occurrence.end);
        }
    }
    if selected.is_empty() {
        return Ok(None);
    }
    let mut removed = 0usize;
    for (&start, &end) in &selected {
        removed += end - start;
    }
    let mut out = String::with_capacity(text.len() - removed + selected.len() * PRIVATE.len());
    let mut copied = 0;
    for (start, end) in selected {
        out.push_str(&text[copied..start]);
        out.push_str(PRIVATE);
        copied = end;
    }
    out.push_str(&text[copied..]);
    Ok(Some(out))
}

/// Replaces all 1-2 character pure-word terms in one pass over the word tokens of `text`.
fn scrub_short(text: &str, short1: &[bool], short2: &[bool]) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out: Option<String> = None;
    let mut copied = 0;
    let mut i = 0;
    while i < bytes.len() {
        if !word_byte(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < bytes.len() && word_byte(bytes[i]) {
            i += 1;
        }
        let len = i - start;
        let matched = match len {
            1 if !short1.is_empty() => short1[bytes[start].to_ascii_lowercase() as usize],
            2 if !short2.is_empty() => {
                let first = bytes[start].to_ascii_lowercase() as usize;
                let second = bytes[start + 1].to_ascii_lowercase() as usize;
                short2[(first << 7) | second]
            }
            _ => false,
        };
        // A label put in earlier (`<user>` for a user named "user") stays as it is.
        let label_inside = start > 0 && bytes[start - 1] == b'<' && bytes.get(i) == Some(&b'>');
        if matched && !label_inside {
            let output = out.get_or_insert_with(|| String::with_capacity(text.len()));
            output.push_str(&text[copied..start]);
            output.push_str(PRIVATE);
            copied = i;
        }
    }
    let mut out = out?;
    out.push_str(&text[copied..]);
    Some(out)
}

/// Non-overlapping literal [`PRIVATE`] / [`EMAIL`] labels already in the text, which terms leave
/// alone.
fn label_intervals(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut labels = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(label) = [PRIVATE, EMAIL]
                .into_iter()
                .find(|label| bytes[i..].starts_with(label.as_bytes()))
        {
            let end = i + label.len();
            labels.push((i, end));
            i = end;
            continue;
        }
        i += 1;
    }
    labels
}

fn overlaps_labels(labels: &[(usize, usize)], start: usize, end: usize) -> bool {
    let after = labels.partition_point(|&(label_start, _)| label_start < end);
    after > 0 && labels[after - 1].1 > start
}

fn overlaps_selected(selected: &BTreeMap<usize, usize>, start: usize, end: usize) -> bool {
    if let Some((_, &previous_end)) = selected.range(..=start).next_back()
        && previous_end > start
    {
        return true;
    }
    if let Some((&next_start, _)) = selected.range(start..).next()
        && next_start < end
    {
        return true;
    }
    false
}

/// A trie of the folded character keys of all longer terms, with Aho-Corasick failure links.
struct Automaton {
    fail: Vec<u32>,
    out_link: Vec<u32>,
    edge_start: Vec<u32>,
    edge_keys: Vec<u32>,
    edge_child: Vec<u32>,
    term_head: Vec<u32>,
    pat_next: Vec<u32>,
    pat_chars: Vec<u32>,
    max_chars: usize,
    interner: HashMap<String, u32>,
}

struct AutomatonBuilder {
    term_head: Vec<u32>,
    edges: EdgeMap,
    edge_parent: Vec<u32>,
    edge_key: Vec<u32>,
    edge_child: Vec<u32>,
    pat_next: Vec<u32>,
    pat_chars: Vec<u32>,
    max_chars: usize,
    interner: HashMap<String, u32>,
}

impl AutomatonBuilder {
    fn new() -> Self {
        Self {
            term_head: vec![NO_PATTERN],
            edges: EdgeMap::default(),
            edge_parent: Vec::new(),
            edge_key: Vec::new(),
            edge_child: Vec::new(),
            pat_next: Vec::new(),
            pat_chars: Vec::new(),
            max_chars: 0,
            interner: HashMap::new(),
        }
    }

    fn has_patterns(&self) -> bool {
        !self.pat_chars.is_empty()
    }

    fn add_pattern(&mut self, term: &str) {
        let mut node = 0u32;
        let mut chars = 0usize;
        for ch in term.chars() {
            let key = fold_key_build(ch, &mut self.interner);
            let edge_key = ((node as u64) << 32) | key as u64;
            let new_node = self.term_head.len() as u32;
            let (child, created) = self.edges.get_or_insert(edge_key, new_node);
            if created {
                self.term_head.push(NO_PATTERN);
                self.edge_parent.push(node);
                self.edge_key.push(key);
                self.edge_child.push(child);
            }
            node = child;
            chars += 1;
        }
        let pattern = self.pat_chars.len() as u32;
        self.pat_chars.push(chars as u32);
        self.pat_next.push(self.term_head[node as usize]);
        self.term_head[node as usize] = pattern;
        self.max_chars = self.max_chars.max(chars);
    }

    fn build(self) -> Automaton {
        let AutomatonBuilder {
            term_head,
            edges: _edges,
            edge_parent,
            edge_key: raw_edge_key,
            edge_child: raw_edge_child,
            pat_next,
            pat_chars,
            max_chars,
            interner,
        } = self;
        drop(_edges);

        let nodes = term_head.len();
        let edge_count = raw_edge_key.len();
        let mut edge_start = vec![0u32; nodes + 1];
        for &parent in &edge_parent {
            edge_start[parent as usize + 1] += 1;
        }
        for index in 0..nodes {
            edge_start[index + 1] += edge_start[index];
        }
        let mut edge_keys = vec![0u32; edge_count];
        let mut edge_child = vec![0u32; edge_count];
        let mut cursor = edge_start[..nodes].to_vec();
        for index in 0..edge_count {
            let parent = edge_parent[index] as usize;
            let position = cursor[parent] as usize;
            cursor[parent] += 1;
            edge_keys[position] = raw_edge_key[index];
            edge_child[position] = raw_edge_child[index];
        }
        // Lookups binary-search each node's sorted edges; most nodes have one edge, the root
        // has at most one per distinct character key.
        for node in 0..nodes {
            let start = edge_start[node] as usize;
            let end = edge_start[node + 1] as usize;
            if end - start > 16 {
                let mut edges: Vec<(u32, u32)> = (start..end)
                    .map(|index| (edge_keys[index], edge_child[index]))
                    .collect();
                edges.sort_unstable_by_key(|&(key, _)| key);
                for (offset, (key, child)) in edges.into_iter().enumerate() {
                    edge_keys[start + offset] = key;
                    edge_child[start + offset] = child;
                }
                continue;
            }
            for i in (start + 1)..end {
                let key = edge_keys[i];
                let child = edge_child[i];
                let mut j = i;
                while j > start && edge_keys[j - 1] > key {
                    edge_keys[j] = edge_keys[j - 1];
                    edge_child[j] = edge_child[j - 1];
                    j -= 1;
                }
                edge_keys[j] = key;
                edge_child[j] = child;
            }
        }

        let mut fail = vec![0u32; nodes];
        let mut out_link = vec![0u32; nodes];
        let mut queue = Vec::with_capacity(nodes);
        for position in edge_start[0] as usize..edge_start[1] as usize {
            queue.push(edge_child[position]);
        }
        let mut queue_index = 0;
        while queue_index < queue.len() {
            let node = queue[queue_index];
            queue_index += 1;
            let node_index = node as usize;
            for position in edge_start[node_index] as usize..edge_start[node_index + 1] as usize {
                let key = edge_keys[position];
                let child = edge_child[position];
                let mut fallback = fail[node_index];
                let failure = loop {
                    if let Some(next) =
                        lookup_edge(&edge_start, &edge_keys, &edge_child, fallback, key)
                    {
                        break next;
                    }
                    if fallback == 0 {
                        break 0;
                    }
                    fallback = fail[fallback as usize];
                };
                fail[child as usize] = failure;
                let failure_index = failure as usize;
                out_link[child as usize] = if term_head[failure_index] != NO_PATTERN {
                    failure
                } else {
                    out_link[failure_index]
                };
                queue.push(child);
            }
        }

        Automaton {
            fail,
            out_link,
            edge_start,
            edge_keys,
            edge_child,
            term_head,
            pat_next,
            pat_chars,
            max_chars,
            interner,
        }
    }
}

#[derive(Default)]
struct EdgeMap {
    keys: Vec<u64>,
    values: Vec<u32>,
    len: usize,
}

impl EdgeMap {
    fn get_or_insert(&mut self, key: u64, new_value: u32) -> (u32, bool) {
        if self.values.is_empty() || (self.len + 1) * 10 >= self.values.len() * 7 {
            self.grow();
        }
        let mask = self.values.len() - 1;
        let mut position = (mix64(key) as usize) & mask;
        loop {
            let value = self.values[position];
            if value == 0 {
                self.keys[position] = key;
                self.values[position] = new_value;
                self.len += 1;
                return (new_value, true);
            }
            if self.keys[position] == key {
                return (value, false);
            }
            position = (position + 1) & mask;
        }
    }

    fn grow(&mut self) {
        let capacity = if self.values.is_empty() {
            64
        } else {
            self.values.len() * 2
        };
        let mut keys = vec![0u64; capacity];
        let mut values = vec![0u32; capacity];
        let mask = capacity - 1;
        for index in 0..self.values.len() {
            if self.values[index] == 0 {
                continue;
            }
            let key = self.keys[index];
            let mut position = (mix64(key) as usize) & mask;
            while values[position] != 0 {
                position = (position + 1) & mask;
            }
            keys[position] = key;
            values[position] = self.values[index];
        }
        self.keys = keys;
        self.values = values;
    }
}

fn mix64(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

#[inline]
fn lookup_edge(
    edge_start: &[u32],
    edge_keys: &[u32],
    edge_child: &[u32],
    node: u32,
    key: u32,
) -> Option<u32> {
    let index = node as usize;
    let start = edge_start[index] as usize;
    let end = edge_start[index + 1] as usize;
    if start == end {
        return None;
    }
    if end - start == 1 {
        return (edge_keys[start] == key).then_some(edge_child[start]);
    }
    match edge_keys[start..end].binary_search(&key) {
        Ok(found) => Some(edge_child[start + found]),
        Err(_) => None,
    }
}

/// The single ASCII lowercase character key of `ch`, if its lowercase form is one ASCII char.
/// ASCII keys are their lowercase byte (`0..128`); longer lowercase forms are interned above.
fn ascii_lowercase_key(ch: char) -> Option<u32> {
    if ch.is_ascii() {
        return Some(ch.to_ascii_lowercase() as u32);
    }
    let mut lower = ch.to_lowercase();
    let first = lower.next()?;
    (lower.next().is_none() && first.is_ascii()).then_some(first as u32)
}

/// The canonical equivalence key of a character built into the pattern trie.
fn fold_key_build(ch: char, interner: &mut HashMap<String, u32>) -> u32 {
    if let Some(key) = ascii_lowercase_key(ch) {
        return key;
    }
    let folded: String = ch.to_lowercase().collect();
    if let Some(&id) = interner.get(&folded) {
        id
    } else {
        let id = 128 + interner.len() as u32;
        interner.insert(folded, id);
        id
    }
}

impl Automaton {
    fn text_key(&self, ch: char) -> Option<u32> {
        if let Some(key) = ascii_lowercase_key(ch) {
            return Some(key);
        }
        if self.interner.is_empty() {
            return None;
        }
        let folded: String = ch.to_lowercase().collect();
        self.interner.get(&folded).copied()
    }

    #[inline]
    fn step(&self, mut state: u32, key: u32) -> u32 {
        loop {
            if let Some(child) = lookup_edge(
                &self.edge_start,
                &self.edge_keys,
                &self.edge_child,
                state,
                key,
            ) {
                return child;
            }
            if state == 0 {
                return 0;
            }
            state = self.fail[state as usize];
        }
    }

    #[inline]
    fn has_output(&self, state: u32) -> bool {
        if state == 0 {
            return false;
        }
        let state = state as usize;
        self.term_head[state] != NO_PATTERN || self.out_link[state] != 0
    }

    fn push_outputs(
        &self,
        state: u32,
        end: usize,
        start_of: impl Fn(u32) -> usize,
        out: &mut Vec<Occurrence>,
        limit: usize,
    ) -> bool {
        let mut terminal = if self.term_head[state as usize] != NO_PATTERN {
            state
        } else {
            self.out_link[state as usize]
        };
        while terminal != 0 {
            let mut pattern = self.term_head[terminal as usize];
            while pattern != NO_PATTERN {
                if out.len() >= limit {
                    return false;
                }
                let length = self.pat_chars[pattern as usize];
                out.push(Occurrence {
                    priority: pattern,
                    start: start_of(length),
                    end,
                });
                pattern = self.pat_next[pattern as usize];
            }
            terminal = self.out_link[terminal as usize];
        }
        true
    }

    fn occurrences(&self, text: &str, limit: usize) -> Option<Vec<Occurrence>> {
        let mut occurrences = Vec::new();
        if self.pat_chars.is_empty() {
            return Some(occurrences);
        }
        if text.is_ascii() {
            let mut state = 0u32;
            for (index, &byte) in text.as_bytes().iter().enumerate() {
                let key = byte.to_ascii_lowercase() as u32;
                state = self.step(state, key);
                if self.has_output(state)
                    && !self.push_outputs(
                        state,
                        index + 1,
                        |length| index + 1 - length as usize,
                        &mut occurrences,
                        limit,
                    )
                {
                    return None;
                }
            }
        } else {
            let capacity = self.max_chars.min(text.len() + 1).max(1);
            let mut ring = vec![0usize; capacity];
            let mut state = 0u32;
            for (char_index, (byte_index, ch)) in text.char_indices().enumerate() {
                ring[char_index % capacity] = byte_index;
                state = match self.text_key(ch) {
                    Some(key) => self.step(state, key),
                    None => 0,
                };
                if self.has_output(state)
                    && !self.push_outputs(
                        state,
                        byte_index + ch.len_utf8(),
                        |length| {
                            let start_char = char_index + 1 - length as usize;
                            ring[start_char % capacity]
                        },
                        &mut occurrences,
                        limit,
                    )
                {
                    return None;
                }
            }
        }
        Some(occurrences)
    }
}

/// Where the user-folder prefixes begin, in the original scan's order.
const FOLDER_HEADS: [&str; 6] = [
    "/Users/",
    "\\\\Users\\\\",
    "\\Users\\",
    "/home/",
    "\\\\home\\\\",
    "\\home\\",
];

/// `/Users/ana/…`, `/home/ana/…`, `C:\Users\Ana Silva\…` (also JSON-escaped): the folder after
/// `Users` or `home` becomes [`USER`], the rest of the path stays. Windows names have spaces, so
/// the name runs to the next separator, quote, bracket or line end.
fn user_folders(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out: Option<String> = None;
    let mut copied = 0;
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'/' || byte == b'\\' {
            let rest = &text[i..];
            if let Some(head) = FOLDER_HEADS.into_iter().find(|head| rest.starts_with(head)) {
                let after = &rest[head.len()..];
                let name_len = after
                    .as_bytes()
                    .iter()
                    .position(|&byte| {
                        matches!(
                            byte,
                            b'/' | b'\\' | b'"' | b'\'' | b'\n' | b'\r' | b')' | b']' | b',' | b';'
                        )
                    })
                    .unwrap_or(after.len());
                if name_len == 0 {
                    i += head.len();
                    continue;
                }
                let output = out.get_or_insert_with(|| String::with_capacity(text.len()));
                output.push_str(&text[copied..i]);
                output.push_str(head);
                output.push_str(USER);
                i += head.len() + name_len;
                copied = i;
                continue;
            }
        }
        i += 1;
    }
    let mut out = out?;
    out.push_str(&text[copied..]);
    Some(out)
}

/// Replaces every match of `matcher` (which returns the length of a match starting at a byte
/// offset, if one does) with its label. Returns `None` when nothing matched.
fn replace_tokens(
    text: &str,
    matcher: fn(&[u8], usize) -> Option<(usize, &'static str)>,
) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out: Option<String> = None;
    let mut i = 0;
    let mut copied = 0;
    while i < bytes.len() {
        if text.is_char_boundary(i)
            && let Some((len, label)) = matcher(bytes, i)
        {
            let output = out.get_or_insert_with(|| String::with_capacity(text.len()));
            output.push_str(&text[copied..i]);
            output.push_str(label);
            i += len;
            copied = i;
        } else {
            i += 1;
        }
    }
    let mut out = out?;
    out.push_str(&text[copied..]);
    Some(out)
}

fn word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Whether a token may start at `i`: not in the middle of a word, number or address.
fn starts_token(bytes: &[u8], i: usize) -> bool {
    i == 0 || !(word_byte(bytes[i - 1]) || matches!(bytes[i - 1], b'.' | b':' | b'-' | b'@'))
}

fn ends_token(bytes: &[u8], end: usize) -> bool {
    end == bytes.len() || !word_byte(bytes[end])
}

fn email_at(bytes: &[u8], i: usize) -> Option<(usize, &'static str)> {
    let local = |b: u8| word_byte(b) || matches!(b, b'.' | b'%' | b'+' | b'-');
    if !starts_token(bytes, i) || !local(bytes[i]) {
        return None;
    }
    let at = i + bytes[i..].iter().position(|&b| !local(b))?;
    if bytes.get(at) != Some(&b'@') {
        return None;
    }
    let domain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-');
    let end = at + 1 + bytes[at + 1..].iter().take_while(|&&b| domain(b)).count();
    let host = &bytes[at + 1..end];
    let dot = host.iter().rposition(|&b| b == b'.')?;
    (dot > 0 && host.len() - dot > 2).then_some((end - i, EMAIL))
}

fn ipv4_at(bytes: &[u8], i: usize) -> Option<(usize, &'static str)> {
    if !starts_token(bytes, i) {
        return None;
    }
    let mut end = dotted_quad(bytes, i)?;
    // A port goes with it.
    if bytes.get(end) == Some(&b':') {
        let digits = bytes[end + 1..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if (1..=5).contains(&digits) {
            end += 1 + digits;
        }
    }
    ends_token(bytes, end).then_some((end - i, IP))
}

/// Where four dotted decimal parts (each 0 to 255) starting at `i` end, if they do.
fn dotted_quad(bytes: &[u8], i: usize) -> Option<usize> {
    let mut end = i;
    for part in 0..4 {
        if part > 0 {
            if bytes.get(end) != Some(&b'.') {
                return None;
            }
            end += 1;
        }
        let digits = bytes[end..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits == 0 || digits > 3 {
            return None;
        }
        let n: u32 = std::str::from_utf8(&bytes[end..end + digits])
            .ok()?
            .parse()
            .ok()?;
        if n > 255 {
            return None;
        }
        end += digits;
    }
    // A fifth part makes it a version number (`10.0.19045.1`), not an address.
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        return None;
    }
    Some(end)
}

/// Eight hex groups with colons, or fewer around a `::` (at least two, as in `fd00::1`), the last
/// 32 bits possibly written as an IPv4 address (`::ffff:192.168.1.10`), which goes with it, and
/// a trailing `::` too (`2a01:4f8:c0c:1::`). A digit in it is what leaves a Rust path such as
/// `a::b` alone; with only two groups and every colon in a `::` pair, as a path has them, the
/// digit has to be in the last group, so `f32::add` stays too. A bare `::1` (loopback) says
/// nothing about the player.
fn ipv6_at(bytes: &[u8], i: usize) -> Option<(usize, &'static str)> {
    if !starts_token(bytes, i) {
        return None;
    }
    let len = bytes[i..]
        .iter()
        .take_while(|b| b.is_ascii_hexdigit() || **b == b':')
        .count();
    let raw = &bytes[i..i + len];
    let mut trimmed_end = raw.len();
    while trimmed_end > 0 && raw[trimmed_end - 1] == b':' {
        trimmed_end -= 1;
    }
    // One colon after it ends the sentence (`2001:db8::1: refused`); a `::` is the address's.
    let mut token = if raw.len() - trimmed_end >= 2 {
        &raw[..trimmed_end + 2]
    } else {
        &raw[..trimmed_end]
    };
    let mut end = i + token.len();
    // An IPv4 address in the last two groups' place: the hex part is what comes before it.
    let mut quad = false;
    if bytes.get(end) == Some(&b'.')
        && let Some(colon) = token.iter().rposition(|&b| b == b':')
        && let Some(quad_end) = dotted_quad(bytes, i + colon + 1)
    {
        token = &token[..=colon];
        end = quad_end;
        quad = true;
    }
    let hex = if quad {
        &token[..token.len() - 1]
    } else {
        token
    };
    let mut filled_hex = 0usize;
    let mut all_len_ok = true;
    let mut any_digit = false;
    let mut last_nonempty_digit = false;
    let mut group_start = 0usize;
    for position in 0..=hex.len() {
        if position == hex.len() || hex[position] == b':' {
            let group = &hex[group_start..position];
            if group.len() > 4 {
                all_len_ok = false;
            }
            if !group.is_empty() {
                filled_hex += 1;
                let has_digit = group.iter().any(u8::is_ascii_digit);
                any_digit |= has_digit;
                last_nonempty_digit = has_digit;
            }
            group_start = position + 1;
        }
    }
    let filled = filled_hex + if quad { 2 } else { 0 };
    // Every colon in a `::`, as in a code path (`a::b`): only a digit tells an address apart. A
    // single colon never stands in a path, so an address of letters only (`fdab:cdef::abcd`) is
    // hidden too.
    let pathish = colons_paired(token);
    let path_like = !quad && filled == 2 && pathish;
    let has_double_colon = token.windows(2).any(|window| window == b"::");
    let ok = all_len_ok
        && (filled == 8 || (has_double_colon && filled >= 2))
        && (quad || !pathish || any_digit)
        && (!path_like || last_nonempty_digit);
    (ok && ends_token(bytes, end)).then_some((end - i, IP))
}

/// Whether every run of `:` in `token` has even length, i.e. `token.replace("::", "")` contains
/// no `:`.
fn colons_paired(token: &[u8]) -> bool {
    let mut run = 0usize;
    for &byte in token {
        if byte == b':' {
            run += 1;
        } else {
            if !run.is_multiple_of(2) {
                return false;
            }
            run = 0;
        }
    }
    run.is_multiple_of(2)
}

/// `0f8c…-…` (8-4-4-4-12) or the same 32 hex digits without dashes, as accounts are named.
fn uuid_at(bytes: &[u8], i: usize) -> Option<(usize, &'static str)> {
    if !starts_token(bytes, i) {
        return None;
    }
    let hex = |range: std::ops::Range<usize>| {
        bytes
            .get(range)
            .is_some_and(|s| s.iter().all(u8::is_ascii_hexdigit))
    };
    let dashed = [8usize, 13, 18, 23]
        .iter()
        .all(|&d| bytes.get(i + d) == Some(&b'-'))
        && [(0, 8), (9, 13), (14, 18), (19, 23), (24, 36)]
            .iter()
            .all(|&(a, b)| hex(i + a..i + b));
    if dashed && ends_token(bytes, i + 36) {
        return Some((36, UUID));
    }
    (hex(i..i + 32) && ends_token(bytes, i + 32)).then_some((32, UUID))
}

/// Every occurrence of `needle`, in any case, leaving already-inserted [`PRIVATE`] and
/// [`EMAIL`] labels intact.
fn replace_any_case(text: &str, needle: &str, label: &str) -> Option<String> {
    let mut out: Option<String> = None;
    let mut copied = 0;
    let mut start = 0;
    while start < text.len() {
        if let Some(kept) = [PRIVATE, EMAIL]
            .into_iter()
            .find(|l| text[start..].starts_with(l))
        {
            start += kept.len();
            continue;
        }
        if let Some(end) = matches_at(text, start, needle) {
            let output = out.get_or_insert_with(|| String::with_capacity(text.len()));
            output.push_str(&text[copied..start]);
            output.push_str(label);
            copied = end;
            start = end;
        } else {
            start += text[start..].chars().next().map_or(1, char::len_utf8);
        }
    }
    let mut out = out?;
    out.push_str(&text[copied..]);
    Some(out)
}

/// Whole-word occurrences of `word`, in any case.
fn replace_word(text: &str, word: &str, label: &str) -> Option<String> {
    // Compared on the text as it is, a character at a time: lowercasing the whole text would
    // change byte lengths outside ASCII (`İ` is 2 bytes and lowercases to 3), and its offsets
    // would no longer point into the text.
    let bytes = text.as_bytes();
    let mut out: Option<String> = None;
    let mut copied = 0;
    let mut start = 0;
    while start < text.len() {
        let end = matches_at(text, start, word);
        let replaced = end.filter(|&end| {
            let alone = (start == 0 || !word_byte(bytes[start - 1])) && ends_token(bytes, end);
            // A label put in earlier (`<user>` for a user named "user") stays as it is.
            let label_inside =
                start > 0 && bytes[start - 1] == b'<' && bytes.get(end) == Some(&b'>');
            alone && !label_inside
        });
        if let Some(end) = replaced {
            let output = out.get_or_insert_with(|| String::with_capacity(text.len()));
            output.push_str(&text[copied..start]);
            output.push_str(label);
            copied = end;
            start = end;
        } else {
            start += text[start..].chars().next().map_or(1, char::len_utf8);
        }
    }
    let mut out = out?;
    out.push_str(&text[copied..]);
    Some(out)
}

/// Where `word` ends when it starts at byte `at` of `text`, each character compared in any case.
fn matches_at(text: &str, at: usize, word: &str) -> Option<usize> {
    let mut hay = text[at..].chars();
    let mut end = at;
    for w in word.chars() {
        let h = hay.next()?;
        if h != w && !h.to_lowercase().eq(w.to_lowercase()) {
            return None;
        }
        end += h.len_utf8();
    }
    Some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lowercased haystack and the text must share their character boundaries, not just their
    /// length: `İ` grows by a byte and U+212A shrinks by two, so a text holding two `İ` and a
    /// U+212A kept its length while its offsets moved, and a later match sliced mid-character.
    #[test]
    fn a_text_whose_lowercase_moves_its_boundaries_is_matched_as_it_is() {
        let s = Scrubber::bare().with_user("i\u{307}");
        assert_eq!(s.scrub("\u{130}\u{130}\u{212A}"), "\u{130}\u{130}\u{212A}");
        // A name that is there, in another case, is still hidden.
        assert_eq!(
            s.scrub("\u{130}\u{130}\u{212A} ANA"),
            "\u{130}\u{130}\u{212A} ANA"
        );
        assert_eq!(
            Scrubber::bare().with_user("ana").scrub("aNa here"),
            "<user> here"
        );
    }

    /// Unicode elsewhere in the text, whose lowercase has another byte length, leaves the
    /// matching of a name in any case as it is.
    #[test]
    fn a_name_in_another_case_is_hidden_beside_unicode() {
        let s = Scrubber::bare().term("Zq").with_user("ana");
        assert_eq!(
            s.scrub("\u{130}stanbul \u{212A}: zQ quit, ZQ (Zqueue) ANA ok"),
            "\u{130}stanbul \u{212A}: <private> quit, <private> (Zqueue) <user> ok"
        );
    }

    #[test]
    fn user_folders_lose_their_name() {
        let s = Scrubber::bare();
        assert_eq!(
            s.scrub("at /Users/ana.b/code/horizon/src/main.rs:10"),
            "at /Users/<user>/code/horizon/src/main.rs:10"
        );
        assert_eq!(
            s.scrub("/home/ana/.local/share/horizon"),
            "/home/<user>/.local/share/horizon"
        );
        assert_eq!(
            s.scrub("C:\\Users\\Ana Silva\\x\nnext"),
            "C:\\Users\\<user>\\x\nnext"
        );
        assert_eq!(s.scrub(r"C:\Users\ana\AppData"), r"C:\Users\<user>\AppData");
        assert_eq!(
            s.scrub(r#"{"path":"C:\\Users\\ana\\AppData"}"#),
            r#"{"path":"C:\\Users\\<user>\\AppData"}"#
        );
        assert_eq!(s.scrub("/usr/home/"), "/usr/home/");
    }

    #[test]
    fn the_user_name_goes_wherever_it_stands_alone() {
        let s = Scrubber::bare().with_user("ludo");
        assert_eq!(
            s.scrub("Ludo's machine, user ludo"),
            "<user>'s machine, user <user>"
        );
        assert_eq!(s.scrub("ludovic"), "ludovic");
        assert_eq!(Scrubber::bare().with_user("al").scrub("al"), "al");
        assert_eq!(
            Scrubber::bare()
                .with_user("user")
                .scrub(r"C:\Users\user\AppData, user"),
            r"C:\Users\<user>\AppData, <user>"
        );
    }

    #[test]
    fn addresses_and_accounts_are_hidden() {
        let s = Scrubber::bare();
        assert_eq!(s.scrub("joined 192.168.1.20:25565 ok"), "joined <ip> ok");
        assert_eq!(s.scrub("from 10.0.0.1."), "from <ip>.");
        assert_eq!(s.scrub("[2a01:e0a:1f2::5]"), "[<ip>]");
        assert_eq!(
            s.scrub("joined [fd00::1]:25565 ok"),
            "joined [<ip>]:25565 ok"
        );
        assert_eq!(s.scrub("via fe80::1%eth0"), "via <ip>%eth0");
        assert_eq!(
            s.scrub("from ::ffff:192.168.1.10 and fd00::192.168.1.10."),
            "from <ip> and <ip>."
        );
        assert_eq!(
            s.scrub("net 2a01:4f8:c0c:1::/64 and fd00:1::, 2001:db8::1: refused"),
            "net <ip>/64 and <ip>, <ip>: refused"
        );
        assert_eq!(
            s.scrub("letters only: fdab:cdef::abcd, dead:beef:cafe:face:dead:beef:cafe:face"),
            "letters only: <ip>, <ip>"
        );
        assert_eq!(s.scrub("mail ana.b+mc@example.org now"), "mail <email> now");
        assert_eq!(
            s.scrub(
                "uuid 069a79f4-44e9-4726-a5be-fca90e38aaf5 and 069a79f444e94726a5befca90e38aaf5"
            ),
            "uuid <uuid> and <uuid>"
        );
    }

    #[test]
    fn code_and_versions_are_left_alone() {
        let s = Scrubber::bare();
        for text in [
            "std::panicking::begin_panic (src/game.rs:12:5)",
            "a::b::c",
            "f32::abs, f64::add(x), u8::MAX, d3d12::Device::new",
            "driver 31.0.15.3623, Windows 10.0.19045.1",
            "wgpu 30.0.1",
            "commit 9fceb02d0ae598e95dc970b74767f19372d61af8",
            "user@host",
        ] {
            assert_eq!(s.scrub(text), text);
        }
    }

    #[test]
    fn known_private_terms_go_first() {
        let s = Scrubber::bare()
            .term("My World")
            .term("play.example.net")
            .term("ab");
        assert_eq!(
            s.scrub("Saving My World; joined play.example.net:25565, ab"),
            "Saving <private>; joined <private>:25565, <private>"
        );
    }

    #[test]
    fn longer_terms_win_over_shorter_overlapping_ones_in_any_order() {
        let short_first = Scrubber::bare().term("foo").term("foo bar");
        assert_eq!(short_first.scrub("foo bar"), "<private>");
        let long_first = Scrubber::bare().term("foo bar").term("foo");
        assert_eq!(long_first.scrub("foo bar"), "<private>");
        // Longest-first is by term priority, not leftmost start: `cdef` replaces first, and the
        // overlapping `abc` that starts earlier is not replaced afterwards.
        let overlapping = Scrubber::bare().term("abc").term("cdef");
        assert_eq!(overlapping.scrub("abcdef"), "ab<private>");
        // Duplicates stay exact and case-sensitive; the same word in another case is yet another
        // term but hides the same text.
        let dedup = Scrubber::bare().term("Foo").term("Foo").term("foo");
        assert_eq!(dedup.scrub("Foo foo FOO"), "<private> <private> <private>");
    }

    #[test]
    fn unicode_terms_match_per_character_as_matches_at_does() {
        let s = Scrubber::bare().term("Kelvin").term("i\u{307}");
        // `K` (Kelvin sign) lowercases to ASCII `k`; a multi-character lowercase (`İ` -> `i` plus
        // a combining dot) only matches the same single source character, not two characters.
        assert_eq!(
            s.scrub("kelvin KELVIN \u{130} i\u{307} İ"),
            "<private> <private> \u{130} <private> \u{130}"
        );
    }

    #[test]
    fn short_terms_keep_unicode_folding_on_non_ascii_input() {
        assert_eq!(
            Scrubber::bare().term("K").scrub("K \u{212A} k"),
            "<private> <private> <private>"
        );
        assert_eq!(
            Scrubber::bare()
                .term("ok")
                .scrub("OK o\u{212A} O\u{212A} ok"),
            "<private> <private> <private> <private>"
        );
    }

    #[test]
    fn dense_overlapping_terms_fall_back_without_losing_matches() {
        let s = Scrubber::bare().term("aaaa").term("aaa");
        let text = "a".repeat(65_536);
        assert_eq!(s.scrub(&text), "<private>".repeat(16_384));
    }

    #[test]
    fn longer_terms_match_in_any_case_without_corrupting_labels() {
        let s = Scrubber::bare()
            .term("secret-smp.example.net")
            .term("bücher.example")
            .term("rat");
        assert_eq!(
            s.scrub("kicked by SECRET-SMP.example.net and BÜCHER.example (rAt)"),
            "kicked by <private> and <private> (<private>)"
        );
        let s = Scrubber::bare().term("EXAMPLE.NET").term("mail");
        assert_eq!(s.scrub("by ana.b@example.net"), "by <email>");
    }

    #[test]
    fn a_short_term_is_hidden_only_as_a_whole_word() {
        let s = Scrubber::bare().term("ab").term("Z");
        assert_eq!(
            s.scrub("about ab_c cab ab, (AB) z: Zed a_z 1ab ab1 ab"),
            "about ab_c cab <private>, (<private>) <private>: Zed a_z 1ab ab1 <private>"
        );
        // Longer terms still match inside words.
        assert_eq!(Scrubber::bare().term("abc").scrub("xabcx"), "x<private>x");
    }

    /// The pre-optimization scrub pipeline, kept as a byte-identical oracle for the fast paths.
    fn sequential_scrub(text: &str, terms: &[String], user: Option<&str>) -> String {
        let mut out = replace_tokens(text, email_at).unwrap_or_else(|| text.to_owned());
        let mut ordered: Vec<&String> = terms.iter().collect();
        ordered.sort_by_key(|term| std::cmp::Reverse(term.len()));
        for term in ordered {
            let replaced = if term.trim().len() >= 3 {
                replace_any_case(&out, term, PRIVATE)
            } else {
                replace_word(&out, term, PRIVATE)
            };
            if let Some(replaced) = replaced {
                out = replaced;
            }
        }
        out = legacy_user_folders(&out);
        out = replace_tokens(&out, ipv4_at).unwrap_or(out);
        out = replace_tokens(&out, legacy_ipv6_at).unwrap_or(out);
        out = replace_tokens(&out, uuid_at).unwrap_or(out);
        if let Some(user) = user
            && let Some(replaced) = replace_word(&out, user, USER)
        {
            out = replaced;
        }
        out
    }

    /// The original folder scan, before the byte scanner replaced it.
    fn legacy_user_folders(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        'scan: while !rest.is_empty() {
            for parent in ["Users", "home"] {
                for sep in ["/", "\\\\", "\\"] {
                    let head = format!("{sep}{parent}{sep}");
                    if let Some(after) = rest.strip_prefix(head.as_str()) {
                        let name_len = after
                            .find(|c: char| {
                                matches!(
                                    c,
                                    '/' | '\\' | '"' | '\'' | '\n' | '\r' | ')' | ']' | ',' | ';'
                                )
                            })
                            .unwrap_or(after.len());
                        out.push_str(&head);
                        if name_len > 0 {
                            out.push_str(USER);
                        }
                        rest = &after[name_len..];
                        continue 'scan;
                    }
                }
            }
            let c = rest.chars().next().unwrap_or_default();
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
        out
    }

    /// The original IPv6 scan, before it was rewritten over bytes.
    fn legacy_ipv6_at(bytes: &[u8], i: usize) -> Option<(usize, &'static str)> {
        if !starts_token(bytes, i) {
            return None;
        }
        let len = bytes[i..]
            .iter()
            .take_while(|b| b.is_ascii_hexdigit() || **b == b':')
            .count();
        let token = std::str::from_utf8(&bytes[i..i + len]).ok()?;
        // One colon after it ends the sentence (`2001:db8::1: refused`); a `::` is the address's.
        let trimmed = token.trim_end_matches(':');
        let mut token = if token.len() - trimmed.len() >= 2 {
            &token[..trimmed.len() + 2]
        } else {
            trimmed
        };
        let mut end = i + token.len();
        // An IPv4 address in the last two groups' place: the hex part is what comes before it.
        let mut quad = false;
        if bytes.get(end) == Some(&b'.')
            && let Some(colon) = token.rfind(':')
            && let Some(quad_end) = dotted_quad(bytes, i + colon + 1)
        {
            token = &token[..=colon];
            end = quad_end;
            quad = true;
        }
        let hex = if quad {
            &token[..token.len() - 1]
        } else {
            token
        };
        let groups: Vec<&str> = hex.split(':').collect();
        let filled = groups.iter().filter(|g| !g.is_empty()).count() + if quad { 2 } else { 0 };
        let digit = |g: &&str| g.bytes().any(|b| b.is_ascii_digit());
        // Every colon in a `::`, as in a code path (`a::b`): only a digit tells an address apart.
        // A single colon never stands in a path, so an address of letters only
        // (`fdab:cdef::abcd`) is hidden too.
        let pathish = !token.replace("::", "").contains(':');
        let path_like = !quad && filled == 2 && pathish;
        let ok = groups.iter().all(|g| g.len() <= 4)
            && (filled == 8 || (token.contains("::") && filled >= 2))
            && (quad || !pathish || groups.iter().any(digit))
            && (!path_like
                || groups
                    .iter()
                    .rev()
                    .find(|g| !g.is_empty())
                    .is_some_and(digit));
        (ok && ends_token(bytes, end)).then_some((end - i, IP))
    }

    fn scrubber_for_terms(terms: &[String], user: Option<&str>) -> (Scrubber, Vec<String>) {
        let mut scrubber = match user {
            Some(user) => Scrubber::bare().with_user(user),
            None => Scrubber::bare(),
        };
        let mut kept: Vec<String> = Vec::new();
        for term in terms {
            if !term.trim().is_empty() && !kept.contains(term) {
                kept.push(term.clone());
                scrubber = scrubber.term(term.as_str());
            }
        }
        (scrubber, kept)
    }

    struct DetRng(u64);

    impl DetRng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }

        fn pick<'a>(&mut self, choices: &[&'a str]) -> &'a str {
            choices[self.below(choices.len())]
        }
    }

    fn random_terms_and_text(seed: u64, edge_cases: bool) -> (Vec<String>, String) {
        let mut rng = DetRng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let term_atoms: &[&str] = if edge_cases {
            &[
                "a",
                "b",
                "A",
                "z",
                "Z",
                "0",
                "_",
                " ",
                "  ",
                "\t",
                "<",
                ">",
                "<p",
                "e>",
                "ab",
                "AB",
                "aB",
                "abc",
                "ABC",
                "foo",
                "FOO",
                "bar",
                "foo bar",
                "foo<bar",
                "<private>",
                "private",
                "email",
                "<email>",
                "é",
                "É",
                "K",
                "İ",
                "i\u{307}",
                "ß",
                "ſ",
                "中",
                "Σ",
                "ς",
                "σ",
                "-",
                ".",
                ":",
                "/",
                "\\",
                "@",
            ]
        } else {
            &[
                "a", "b", "A", "z", "Z", "0", "_", "-", ".", ":", "/", "\\", "@", "ab", "AB", "aB",
                "abc", "ABC", "foo", "FOO", "bar", "foo bar", "secret", "é", "É", "K", "İ",
                "i\u{307}", "ß", "ſ", "中", "Σ", "ς", "σ",
            ]
        };
        let text_atoms: &[&str] = &[
            "a",
            "b",
            " ",
            "  ",
            "\t",
            "\n",
            "ab",
            "abc",
            "foo",
            "bar",
            "foo bar",
            "FOO",
            "secret-smp.example.net",
            "bücher.example",
            "<private>",
            "<email>",
            "<user>",
            "<ab>",
            "<K>",
            "<x>",
            "é",
            "É",
            "K",
            "k",
            "K",
            "İ",
            "i\u{307}",
            "ß",
            "ſ",
            "中",
            "Σ",
            "ς",
            "σ",
            "-",
            ".",
            ":",
            "/",
            "\\",
            "@",
            ",",
            ";",
            ")",
            "]",
            "'",
            "\"",
            "ana.b+mc@example.org",
            "192.168.1.20:25565",
            "fd00::1",
            "2001:db8::1:",
            "069a79f4-44e9-4726-a5be-fca90e38aaf5",
            "/home/ana/x",
            "C:\\Users\\Ana Silva\\x",
        ];
        let nterms = rng.below(8);
        let mut terms = Vec::new();
        for _ in 0..nterms {
            let parts = 1 + rng.below(3);
            let mut term = String::new();
            for _ in 0..parts {
                term.push_str(rng.pick(term_atoms));
            }
            if edge_cases && rng.below(6) == 0 {
                term.push(' ');
            }
            if edge_cases && rng.below(10) == 0 {
                term.insert(0, ' ');
            }
            terms.push(term);
        }
        let ntext = rng.below(24);
        let mut text = String::new();
        for _ in 0..ntext {
            if !terms.is_empty() && rng.below(4) == 0 {
                let term = &terms[rng.below(terms.len())];
                match rng.below(3) {
                    0 => text.push_str(term),
                    1 => text.push_str(&term.to_uppercase()),
                    _ => text.push_str(&term.to_lowercase()),
                }
            } else {
                text.push_str(rng.pick(text_atoms));
            }
        }
        (terms, text)
    }

    #[test]
    fn scrub_matches_sequential_reference_on_deterministic_random_cases() {
        for seed in 0..300u64 {
            let edge_cases = seed.is_multiple_of(3);
            let (terms, text) = random_terms_and_text(seed, edge_cases);
            let user = (seed % 4 == 0).then_some("Ana");
            let (scrubber, kept) = scrubber_for_terms(&terms, user);
            assert_eq!(
                scrubber.scrub(&text),
                sequential_scrub(&text, &kept, user),
                "seed={seed} terms={terms:?} text={text:?}"
            );
        }
    }

    #[test]
    fn empty_terms_are_ignored_and_knows_is_exact() {
        let s = Scrubber::bare()
            .term("")
            .term("   ")
            .term("\t\n")
            .term("Secret");
        assert_eq!(s.terms.len(), 1);
        assert_eq!(
            s.scrub("Secret secret SECRET"),
            "<private> <private> <private>"
        );
        assert!(s.knows("Secret"));
        assert!(!s.knows("secret"));
        assert!(!s.knows(""));
        assert!(!s.knows("   "));
        assert!(!s.knows("Secret "));

        let s = s.term("Secret").term("").term("  ");
        assert_eq!(s.terms.len(), 1);
        assert_eq!(s.scrub("Secret"), "<private>");

        let empty = Scrubber::bare().term("").term(" \u{2003}\n");
        assert!(empty.terms.is_empty());
        assert_eq!(empty.scrub("plain /home/ana/x"), "plain /home/<user>/x");
    }

    #[test]
    fn dedup_growth_duplicates_and_clone_keep_terms_and_matcher() {
        let mut s = Scrubber::bare();
        let mut expected = Vec::new();
        for i in 0..300 {
            let term = format!("term{i}");
            s = s.term(term.as_str()).term(term.as_str());
            expected.push(term);
            if i % 11 == 0 {
                let other = format!("Term{i}");
                s = s.term(other.as_str());
                expected.push(other);
            }
        }
        assert_eq!(s.terms.len(), expected.len());
        for term in &expected {
            assert!(s.knows(term), "{term:?}");
        }
        assert!(!s.knows("term9999"));

        let before = s.scrub("term0 term299 Term0 missing");
        assert_eq!(before, "<private> <private> <private> missing");
        let cloned = s.clone();
        assert_eq!(cloned.scrub("term0 term299 Term0 missing"), before);
        let extended = cloned.clone().term("newterm");
        assert!(extended.knows("newterm"));
        assert!(!cloned.knows("newterm"));
        assert_eq!(extended.scrub("newterm term0"), "<private> <private>");
        assert_eq!(cloned.scrub("newterm term0"), "newterm <private>");
    }

    #[test]
    fn whole_word_terms_keep_padded_and_non_ascii_rules() {
        let terms: Vec<String> = [
            "ab",
            "Z",
            "é",
            "a?",
            " ab ",
            "secret<tag>",
            "<private>",
            "private",
            "foo bar",
            "foo",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let (s, kept) = scrubber_for_terms(&terms, Some("Ana"));
        for text in [
            "ab xab ab_x <ab> <é> é xé éx é!",
            "a? xa? a?x a?",
            "x ab y  ab  z",
            "secret<tag> <private> private ana ANA",
            "foo bar foo foobar <private>secret<tag>",
        ] {
            assert_eq!(
                s.scrub(text),
                sequential_scrub(text, &kept, Some("Ana")),
                "text={text:?}"
            );
        }
        assert_eq!(
            s.scrub("<private> <email> <ab> private"),
            "<private> <email> <ab> <private>"
        );
    }

    #[test]
    fn unicode_fold_keys_match_per_character_case_folding() {
        let atoms = [
            "a", "A", "b", "B", "k", "K", "s", "S", "i", "I", "İ", "ı", "i\u{307}", "ſ", "K", "é",
            "É", "ß", "ẞ", "Σ", "σ", "ς", "中", "ǅ", "ǆ", "Ǆ", "ﬀ",
        ];
        for atom in atoms {
            let terms = vec![format!("x{atom}z")];
            let (s, kept) = scrubber_for_terms(&terms, None);
            for other in atoms {
                let text = format!("x{other}z");
                assert_eq!(
                    s.scrub(&text),
                    sequential_scrub(&text, &kept, None),
                    "term={terms:?} text={text:?}"
                );
            }
            let mixed = format!("x{}z X{}Z", atom.to_uppercase(), atom);
            assert_eq!(
                s.scrub(&mixed),
                sequential_scrub(&mixed, &kept, None),
                "term={terms:?} text={mixed:?}"
            );
        }
    }

    #[test]
    fn dense_match_overflow_falls_back_at_the_bound() {
        let s = Scrubber::bare().term("abc");
        let at_bound = "abc".repeat(MAX_OCCURRENCES);
        assert_eq!(s.scrub(&at_bound), PRIVATE.repeat(MAX_OCCURRENCES));
        let over_bound = "abc".repeat(MAX_OCCURRENCES + 1);
        assert_eq!(s.scrub(&over_bound), PRIVATE.repeat(MAX_OCCURRENCES + 1));
    }

    #[test]
    fn address_and_folder_scans_match_previous_algorithms() {
        let atoms = [
            "a", "b", "c", "d", "e", "f", "0", "1", "9", "A", "B", "F", ":", "::", ":::", ".",
            "255", "256", "/", "\\", "Users", "home", "x", "\"", "'", "\n", "\r", ")", "]", ",",
            ";", " ", "é", "中", "İ", "K",
        ];
        let mut rng = DetRng(0x0abc_def1_2345_6789);
        for _ in 0..1_000 {
            let mut text = String::new();
            for _ in 0..rng.below(10) {
                text.push_str(rng.pick(&atoms));
            }
            for (index, _) in text.char_indices() {
                assert_eq!(
                    ipv6_at(text.as_bytes(), index),
                    legacy_ipv6_at(text.as_bytes(), index),
                    "ipv6 text={text:?} index={index}"
                );
            }
            let folders = user_folders(&text).unwrap_or_else(|| text.clone());
            assert_eq!(folders, legacy_user_folders(&text), "folders text={text:?}");
        }
    }
}
