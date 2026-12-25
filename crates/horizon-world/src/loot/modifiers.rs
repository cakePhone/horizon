//! NeoForge global loot modifiers (`LootModifierManager`): every
//! `data/<namespace>/loot_modifiers/<path>.json` is a modifier, applied to
//! each root roll by `priority`, higher first. NeoForge leaves equal
//! priorities unordered; here they run in id order.
//!
//! The built-in `neoforge:add_table` type rolls another loot table and
//! appends its items. Modifiers don't run on nested tables, nor on the table
//! an `add_table` rolls (`getRandomItemsRaw`).

use super::*;
use std::{borrow::Cow, collections::BTreeMap};

/// `IGlobalLootModifier.DEFAULT_PRIORITY`.
const DEFAULT_PRIORITY: i32 = 1000;
/// The most modifiers one load keeps: each runs on every root roll.
const MAX_MODIFIERS: usize = 4096;
const FOLDER: &str = "loot_modifiers";

/// One loaded global loot modifier.
#[derive(Clone, Debug)]
pub struct GlobalLootModifier {
    /// The file that defined it, for load-error messages.
    pub file: String,
    pub kind: ModifierKind,
    pub priority: i32,
    /// The loot condition a roll must pass; `None` always applies.
    pub condition: Option<Value>,
}

#[derive(Clone, Debug)]
pub enum ModifierKind {
    /// `neoforge:add_table`: roll `table` and append its items.
    AddTable { table: String },
}

/// The modifiers of one loot-data load, in the order they apply.
#[derive(Clone, Debug, Default)]
pub struct GlobalLootModifiers {
    pub(super) entries: Arc<Vec<GlobalLootModifier>>,
    /// Per-file load errors from this load, also logged.
    errors: Arc<Vec<String>>,
}

impl GlobalLootModifiers {
    pub fn entries(&self) -> &[GlobalLootModifier] {
        &self.entries
    }
    pub fn errors(&self) -> &[String] {
        &self.errors
    }
    /// Keep the modifiers whose condition `bind` accepts; the others are load errors.
    pub(super) fn bind(&mut self, mut bind: impl FnMut(&str, &mut Value) -> io::Result<bool>) {
        if self.entries.is_empty() {
            return;
        }
        let errors = Arc::make_mut(&mut self.errors);
        Arc::make_mut(&mut self.entries).retain_mut(|modifier| {
            let Some(condition) = &mut modifier.condition else {
                return true;
            };
            let bound = bind(&format!("loot modifier {}", modifier.file), condition);
            bound.map_err(|e| report(errors, e.to_string())).is_ok()
        });
    }
}

/// Load the modifiers of `root`'s `data/` and `overlay`'s packs, the top
/// pack's file winning an id. A file that doesn't load is reported and left
/// out; the others still apply.
pub fn load(root: &Path, overlay: &PackOverlay, tables: &LootTables) -> GlobalLootModifiers {
    let mut errors = Vec::new();
    let mut files: BTreeMap<String, Cow<'_, [u8]>> = BTreeMap::new();
    let data = root.join("data");
    for ns in crate::json_folder::namespaces(&data) {
        let Ok(folder) = crate::json_folder::read(&data.join(&ns).join(FOLDER)) else {
            continue;
        };
        for file in folder.files.iter() {
            let id = format!("{ns}:{}", file.name);
            if overlay.hides_id(FOLDER, &id) {
                continue;
            }
            match file.bytes() {
                Ok(bytes) => {
                    files.insert(id, Cow::Owned(bytes.to_vec()));
                }
                Err(e) => report(&mut errors, format!("loot modifier {}: {e}", path_of(&id))),
            }
        }
    }
    for (id, versions) in overlay.kind(FOLDER) {
        files.insert(id.to_owned(), Cow::Borrowed(PackOverlay::top(versions)));
    }
    let mut entries = Vec::new();
    for (id, bytes) in files {
        let file = path_of(&id);
        let parsed = serde_json::from_slice::<Value>(&bytes)
            .map_err(|e| e.to_string())
            .and_then(|value| {
                if !overlay.conditions.allows_id(&value, FOLDER, &id) {
                    return Ok(None);
                }
                parse(&id, &file, &value, tables).map(Some)
            });
        match parsed {
            Ok(modifier) => entries.extend(modifier),
            Err(e) => report(&mut errors, format!("loot modifier {file}: {e}")),
        }
    }
    // Stable, so equal priorities keep the id order of `files`.
    entries.sort_by_key(|modifier| std::cmp::Reverse(modifier.priority));
    if entries.len() > MAX_MODIFIERS {
        let extra = entries.len() - MAX_MODIFIERS;
        report(
            &mut errors,
            format!("more than {MAX_MODIFIERS} loot modifiers: the last {extra} are left out"),
        );
        entries.truncate(MAX_MODIFIERS);
    }
    GlobalLootModifiers {
        entries: Arc::new(entries),
        errors: Arc::new(errors),
    }
}

fn report(errors: &mut Vec<String>, message: String) {
    log::error!("{message}");
    errors.push(message);
}

fn path_of(id: &str) -> String {
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    format!("data/{ns}/{FOLDER}/{path}.json")
}

/// `LootModifier.codecStart` and the type's own fields.
fn parse(
    id: &str,
    file: &str,
    value: &Value,
    tables: &LootTables,
) -> Result<GlobalLootModifier, String> {
    if id == "neoforge:global_loot_modifiers" {
        return Err(
            "NeoForge no longer reads a list of modifiers: every file in loot_modifiers \
             applies, ordered by its \"priority\""
                .into(),
        );
    }
    let kind = value["type"].as_str().ok_or("missing \"type\"")?;
    if kind != "neoforge:add_table" {
        return Err(format!("unknown type {kind}"));
    }
    // Skipping the old field would apply the modifier to every table.
    if value.get("conditions").is_some() {
        return Err(
            "\"conditions\" is now one \"condition\" (minecraft:all_of takes several)".into(),
        );
    }
    let condition = value.get("condition").cloned();
    if condition
        .as_ref()
        .is_some_and(|c| !(c.is_object() || c.is_array() || c.is_string()))
    {
        return Err("\"condition\" is not a loot condition".into());
    }
    let priority = match value.get("priority") {
        None => DEFAULT_PRIORITY,
        Some(priority) => priority
            .as_i64()
            .and_then(|priority| i32::try_from(priority).ok())
            .ok_or("\"priority\" is not an integer")?,
    };
    let table = value["table"].as_str().ok_or("missing \"table\"")?;
    let table = if table.contains(':') {
        table.to_owned()
    } else {
        format!("minecraft:{table}")
    };
    if !tables.contains_key(&table) {
        return Err(format!("table {table} does not exist"));
    }
    Ok(GlobalLootModifier {
        file: file.to_owned(),
        kind: ModifierKind::AddTable { table },
        priority,
        condition,
    })
}

impl<R: RandomSource> Context<'_, '_, R> {
    /// The end of a root roll (`LootTable.getRandomItems`): its table id is
    /// known, and the global modifiers run on what it dropped. A roll that
    /// threw keeps its stacks and runs no further modifier.
    pub(super) fn finish_root(&mut self, table: Option<&str>, items: &mut Vec<LootStack>) {
        self.query.finish(table);
        let data = self.data;
        for modifier in data.global_loot_modifiers.entries() {
            if self.thrown {
                return;
            }
            let applies = (modifier.condition.as_ref()).is_none_or(|c| self.condition(c));
            if !applies || self.thrown {
                continue;
            }
            let ModifierKind::AddTable { table } = &modifier.kind;
            if let Some(json) = data.tables.get(table) {
                self.table_raw(table, json, &mut |c, stack| c.data.split(stack, items));
            }
        }
    }
}
