//! Batch rename: the pure rule engine behind the batch rename dialog.
//!
//! The four rule pages (find/replace, insert, numbering, manual) each produce one target name per
//! item ([`target_names`]); [`preview`] checks those names against Windows' file name rules and
//! against the names already in each folder, and [`plan_execution`] orders the accepted changes
//! into phases that keep swaps, chains and folder/child pairs safe to execute.
//!
//! Nothing here touches the UI or the file system: the caller supplies the items, each folder's
//! existing names ([`Siblings`]) and, for the date fields, the local UTC offset ([`EvalContext`]).

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use regex::{Regex, RegexBuilder};

use crate::path::{self, NameError};
use crate::sort::natural_cmp;

/// Zero padding wider than this is capped, so a mistyped width cannot blow up a name.
const MAX_PAD_WIDTH: usize = 32;

/// Largest number [`NumberStyle::ChineseLower`] writes; above it Arabic digits are used.
const MAX_CHINESE: i64 = 9_999_999_999;

/// One entry of the batch: everything a rule may read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameItem {
    /// Stable row id (the app's entry id); manual edits are keyed by it.
    pub id: u64,
    /// Full path of the entry; its folder is the one conflict checks look at.
    pub path: PathBuf,
    /// Current file name, extension included.
    pub name: String,
    /// Folder or file; folders have no extension.
    pub is_dir: bool,
    /// Size in bytes; 0 for folders.
    pub size: u64,
    /// Last write time; `None` when unknown.
    pub modified: Option<SystemTime>,
    /// Creation time; `None` when unknown (search hits often have none).
    pub created: Option<SystemTime>,
}

/// The four rule pages of the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RenameMode {
    /// Chain of find/replace rules.
    FindReplace,
    /// Insert text, a number or metadata at a position.
    Insert,
    /// Replace the whole main name with a counted series.
    Numbering,
    /// Names typed by the user.
    Manual,
}

/// A case transform applied once, after every find/replace rule has run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaseTransform {
    /// Leave the case alone.
    #[default]
    None,
    /// Every character lowercased.
    Lowercase,
    /// Every character uppercased.
    Uppercase,
    /// First character of each word uppercased; words end at whitespace, `-` and `_`.
    TitleCase,
}

/// One find/replace rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindReplaceRule {
    /// Text (matched literally) or pattern to find; empty means "does nothing".
    pub find: String,
    /// Replacement; `$1` and friends expand in regex mode only.
    pub replace: String,
    /// Treat `find` as a regular expression.
    pub use_regex: bool,
    /// Match case exactly; false is case insensitive.
    pub case_sensitive: bool,
}

/// The find/replace page: rules chained in order over the working text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FindReplaceConfig {
    /// Rules in the order they are applied.
    pub rules: Vec<FindReplaceRule>,
    /// Replace in the extension too; the working text is the whole name then.
    pub include_extension: bool,
    /// Applied once, after the last rule.
    pub case_transform: CaseTransform,
}

/// What the insert page puts into the name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InsertContent {
    /// Fixed text.
    Text(String),
    /// The row's number in the current list order.
    Sequence(NumberSpec),
    /// A piece of the entry's own metadata.
    Metadata(MetadataField),
}

/// Entry metadata that can be inserted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetadataField {
    /// Modification date, `%Y%m%d`.
    ModifiedDate,
    /// Modification date and time, `%Y%m%d%H%M%S`.
    ModifiedDateTime,
    /// Creation date, `%Y%m%d`.
    CreatedDate,
    /// Name of the folder the entry is in.
    ParentFolder,
    /// The entry's extension, without the dot.
    Extension,
}

/// Where the inserted content goes: inside the main name unless stated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertPosition {
    /// Start of the main name.
    Start,
    /// After the `after`-th character (Unicode scalar) of the main name, counted from its start,
    /// or from its end when `from_end` (0 is the end). Out of range clamps.
    At {
        /// Character count to skip.
        after: usize,
        /// Count from the end of the main name instead of its start.
        from_end: bool,
    },
    /// End of the main name, or after the whole name when `include_extension`.
    End {
        /// Insert after the extension instead of before it.
        include_extension: bool,
    },
}

/// The insert page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertConfig {
    /// What to insert.
    pub content: InsertContent,
    /// Where to insert it.
    pub position: InsertPosition,
}

/// How a number is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberStyle {
    /// `1`, `2`, `3`, ...; the only style that zero pads.
    Arabic,
    /// `a`, `b`, ... `z`, `aa`, `ab`, ... (bijective base 26).
    LowerAlpha,
    /// `A`, `B`, ... `Z`, `AA`, ... (bijective base 26).
    UpperAlpha,
    /// `一`, `二`, ... `十`, ... `百`, ...; numbers above 9,999,999,999 stay Arabic.
    ChineseLower,
}

/// A number series: `start`, `start + step`, `start + 2 * step`, ...
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumberSpec {
    /// First number; negative values count as 0.
    pub start: i64,
    /// Distance between neighbours; values below 1 count as 1.
    pub step: i64,
    /// Zero pad [`NumberStyle::Arabic`] to this width (capped).
    pub width: usize,
    /// How the number is written.
    pub style: NumberStyle,
}

/// The numbering page: the whole main name becomes `prefix + number + suffix`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NumberingConfig {
    /// Text before the number.
    pub prefix: String,
    /// Text after the number.
    pub suffix: String,
    /// The series.
    pub number: NumberSpec,
}

/// List order to sort into; numbering and multi-line paste follow it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenameSort {
    /// The order the rows came in.
    #[default]
    Initial,
    /// By name, natural order (file2 before file10).
    NameAsc,
    /// Reverse of [`RenameSort::NameAsc`].
    NameDesc,
    /// Oldest first.
    ModifiedAsc,
    /// Newest first.
    ModifiedDesc,
    /// Smallest first.
    SizeAsc,
    /// Largest first.
    SizeDesc,
}

/// What the rules compute for one row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewRow {
    /// [`RenameItem::id`] of the row.
    pub id: u64,
    /// Name before renaming.
    pub old_name: String,
    /// Name after renaming (the current name when the row is unchanged or in error).
    pub new_name: String,
    /// What will happen to the row.
    pub status: RowStatus,
}

/// What will happen to a row. The app turns this into its `batch_rename.status.*` texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowStatus {
    /// The name stays as it is.
    Unchanged,
    /// The name changes and may be executed.
    Changed,
    /// Not a valid Windows file name; the error message is already localized.
    InvalidName(NameError),
    /// Another row of the batch ends with the same name in the same folder.
    ConflictDuplicateBatch,
    /// The name belongs to an entry that stays where it is.
    ConflictExisting,
    /// A find/replace rule did not compile; nothing can be previewed until it does.
    RegexError,
}

/// A find/replace rule that did not compile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegexFailure {
    /// Index into [`FindReplaceConfig::rules`].
    pub rule: usize,
    /// The pattern handed to the engine (already escaped in text mode).
    pub pattern: String,
    /// The engine's message, for the dialog's banner.
    pub message: String,
}

impl fmt::Display for RegexFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl RowStatus {
    /// Whether the row blocks execution: an invalid name, a conflict or a broken rule.
    pub const fn is_error(self) -> bool {
        matches!(
            self,
            Self::InvalidName(_)
                | Self::ConflictDuplicateBatch
                | Self::ConflictExisting
                | Self::RegexError
        )
    }

    /// Whether the row will be renamed.
    pub const fn is_changed(self) -> bool {
        matches!(self, Self::Changed)
    }
}

/// Which rules compute the target names: the dialog's page plus that page's settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameRule {
    /// The find/replace page.
    FindReplace(FindReplaceConfig),
    /// The insert page.
    Insert(InsertConfig),
    /// The numbering page.
    Numbering(NumberingConfig),
    /// The manual page; the names come from [`Edits`], the engine only validates them.
    Manual,
}

impl RenameRule {
    /// The page this rule belongs to.
    pub const fn mode(&self) -> RenameMode {
        match self {
            Self::FindReplace(_) => RenameMode::FindReplace,
            Self::Insert(_) => RenameMode::Insert,
            Self::Numbering(_) => RenameMode::Numbering,
            Self::Manual => RenameMode::Manual,
        }
    }
}

/// Manual target names keyed by [`RenameItem::id`]; a row without an entry keeps its name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edits(HashMap<u64, String>);

impl Edits {
    /// No edits: every row keeps its current name.
    pub fn new() -> Self {
        Self::default()
    }

    /// The name typed for `id`, if any.
    pub fn get(&self, id: u64) -> Option<&str> {
        self.0.get(&id).map(String::as_str)
    }

    /// Types a whole file name for `id`.
    pub fn insert(&mut self, id: u64, name: String) {
        self.0.insert(id, name);
    }

    /// Drops the edit of `id`, so the row shows its current name again.
    pub fn remove(&mut self, id: u64) -> Option<String> {
        self.0.remove(&id)
    }

    /// Drops every edit.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Whether no row has an edit.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How many rows have an edit.
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

/// The names already in each folder, keyed by the folder's normalized, lowercased path and held
/// lowercased: Windows compares names case insensitively.
#[derive(Clone, Debug, Default)]
pub struct Siblings(HashMap<PathBuf, HashSet<String>>);

impl Siblings {
    /// Nothing loaded yet; every folder looks empty.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one folder's names as listed; the folder path is normalized and lowercased and
    /// the names lowercased, so any spelling of the path finds them again.
    pub fn add_folder(&mut self, parent: &Path, names: impl IntoIterator<Item = String>) {
        let folder = lower_path(&path::normalize(parent));
        let set = self.0.entry(folder).or_default();
        for name in names {
            set.insert(name.to_lowercase());
        }
    }

    /// Whether that folder already has that name (case insensitive).
    pub fn contains(&self, parent: &Path, name: &str) -> bool {
        self.has(&lower_path(&path::normalize(parent)), &name.to_lowercase())
    }

    /// [`Siblings::contains`] for a folder path that is already normalized and lowercased.
    fn has(&self, folder: &Path, lower_name: &str) -> bool {
        self.0
            .get(folder)
            .is_some_and(|set| set.contains(lower_name))
    }
}

/// What the date fields need from outside: the machine's current UTC offset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvalContext {
    /// Seconds local time is ahead of UTC (+28800 for UTC+8), as `win::clock()` reports it.
    pub utc_offset: i32,
}

/// The whole preview: one row per item, in list order, and the rule that stopped everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    /// One row per [`RenameItem`], in the same order.
    pub rows: Vec<PreviewRow>,
    /// The find/replace rule that did not compile; every row is [`RowStatus::RegexError`] then.
    pub regex_error: Option<RegexFailure>,
}

impl Preview {
    /// How many rows will be renamed.
    pub fn changed_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.status.is_changed())
            .count()
    }

    /// How many rows block execution.
    pub fn error_count(&self) -> usize {
        self.rows.iter().filter(|row| row.status.is_error()).count()
    }

    /// The changes to execute, in list order: `(source path, final name)` per changed row.
    /// This is what [`plan_execution`] and `FileOp::RenameMany` take; error rows are left out.
    pub fn renames(&self, items: &[RenameItem]) -> Vec<(PathBuf, String)> {
        self.rows
            .iter()
            .zip(items)
            .filter(|(row, _)| row.status.is_changed())
            .map(|(row, item)| (item.path.clone(), row.new_name.clone()))
            .collect()
    }
}

/// One rename: `from` takes the name `to_name` in its own folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameStep {
    /// Path before the step.
    pub from: PathBuf,
    /// File name after the step.
    pub to_name: String,
    /// Temp-name step of the staging phase: it must not become part of the undo record.
    pub staged: bool,
}

impl RenameStep {
    /// The path this step ends at.
    pub fn target(&self) -> PathBuf {
        self.from.with_file_name(&self.to_name)
    }
}

/// Steps that must all succeed before the next phase starts; the steps inside one are
/// independent of each other.
pub type RenamePhase = Vec<RenameStep>;

/// Splits a name into main name and extension, the way `path::rename_selection` does: folders
/// have no extension, a single leading dot (`.gitignore`) is all main name, and the extension
/// keeps its dot (`archive.tar.gz` -> `archive.tar` + `.gz`).
pub fn split_name(name: &str, is_dir: bool) -> (&str, &str) {
    if is_dir {
        return (name, "");
    }
    match name.rfind('.') {
        Some(0) | None => (name, ""),
        Some(dot) => (&name[..dot], &name[dot..]),
    }
}

/// The target names of one rule page, in list order, or the first rule that did not compile.
///
/// `items` order is the numbering and paste order, so sort first with [`sort_items`].
pub fn target_names(
    items: &[RenameItem],
    rule: &RenameRule,
    edits: &Edits,
    ctx: &EvalContext,
) -> Result<Vec<String>, RegexFailure> {
    Ok(match rule {
        RenameRule::FindReplace(cfg) => find_replace_names(items, cfg)?,
        RenameRule::Insert(cfg) => insert_names(items, cfg, ctx),
        RenameRule::Numbering(cfg) => numbering_names(items, cfg),
        RenameRule::Manual => items
            .iter()
            .map(|item| match edits.get(item.id) {
                Some(name) => name.to_owned(),
                None => item.name.clone(),
            })
            .collect(),
    })
}

/// Names after the rule plus a status per row: the single authoritative validation pass.
///
/// Status priority, highest first: [`RowStatus::RegexError`] (a rule did not compile, so nothing
/// can be previewed), [`RowStatus::InvalidName`], [`RowStatus::ConflictDuplicateBatch`] (another
/// row ends with the same name in the same folder), [`RowStatus::ConflictExisting`] (the name
/// belongs to an entry that stays where it is), then [`RowStatus::Changed`] or
/// [`RowStatus::Unchanged`].
///
/// A row whose name does not change never carries an error of its own, though its name still
/// counts for its neighbours. A swap (`a` <-> `b`), a chain (`1` -> `2` -> `3`) and a case-only
/// change (`A.txt` -> `a.txt`) are all valid: those targets are given up by this batch.
pub fn preview(
    items: &[RenameItem],
    rule: &RenameRule,
    edits: &Edits,
    siblings: &Siblings,
    ctx: &EvalContext,
) -> Preview {
    let names = match target_names(items, rule, edits, ctx) {
        Ok(names) => names,
        Err(failure) => {
            return Preview {
                rows: items
                    .iter()
                    .map(|item| PreviewRow {
                        id: item.id,
                        old_name: item.name.clone(),
                        new_name: item.name.clone(),
                        status: RowStatus::RegexError,
                    })
                    .collect(),
                regex_error: Some(failure),
            };
        }
    };
    Preview {
        rows: validate(items, &names, siblings),
        regex_error: None,
    }
}

/// Sorts the batch into the order numbering and multi-line paste follow.
pub fn sort_items(items: &mut [RenameItem], sort: RenameSort) {
    match sort {
        RenameSort::Initial => {}
        RenameSort::NameAsc | RenameSort::NameDesc => {
            let descending = sort == RenameSort::NameDesc;
            // natural_cmp wants lowercase input, and cloning a row is cheaper than lowercasing
            // inside every comparison.
            let mut keyed: Vec<(String, RenameItem)> = items
                .iter()
                .map(|item| (item.name.to_lowercase(), item.clone()))
                .collect();
            keyed.sort_by(|a, b| natural_cmp(&a.0, &b.0));
            if descending {
                keyed.reverse();
            }
            for (slot, (_, item)) in items.iter_mut().zip(keyed) {
                *slot = item;
            }
        }
        RenameSort::ModifiedAsc => items.sort_by_key(|item| item.modified),
        RenameSort::ModifiedDesc => items.sort_by_key(|item| Reverse(item.modified)),
        RenameSort::SizeAsc => items.sort_by_key(|item| item.size),
        RenameSort::SizeDesc => items.sort_by_key(|item| Reverse(item.size)),
    }
}

/// A multi-line clipboard split into the lines a paste fills rows with.
///
/// Lines end at `\r\n`, `\n` or `\r`; trailing empty lines are dropped (a spreadsheet's last
/// line), inner ones are kept, and nothing is trimmed on either side of a line.
pub fn paste_lines(text: &str) -> Vec<String> {
    let mut lines = clipboard_lines(text);
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines.into_iter().map(str::to_owned).collect()
}

/// Fills whole target names from a multi-line clipboard, starting at `start_row` and going down.
///
/// The lines are [`paste_lines`]; rows past the end of the list are ignored, and so are clipboard
/// lines past the last row. The text is taken verbatim: no extension is added and an empty line
/// stays an empty (invalid) name. Returns how many rows were filled.
pub fn apply_multiline_paste(
    items: &[RenameItem],
    edits: &mut Edits,
    start_row: usize,
    clipboard: &str,
) -> usize {
    let lines = paste_lines(clipboard);
    let mut filled = 0;
    for (offset, line) in lines.iter().enumerate() {
        let Some(item) = items.get(start_row + offset) else {
            break;
        };
        edits.insert(item.id, line.clone());
        filled += 1;
    }
    filled
}

/// Drops the edit of one row, so it shows its current name again.
pub fn reset_row(edits: &mut Edits, id: u64) {
    edits.remove(id);
}

/// Drops every edit, so the whole column shows the current names again.
pub fn reset_all(edits: &mut Edits) {
    edits.clear();
}

/// Orders a batch into phases the shells execute in sequence.
///
/// `changes` are the accepted rows as `(source path, final file name)`, exactly what
/// [`Preview::renames`] and `FileOp::RenameMany` hold. Every rename stays inside its folder.
///
/// - A source whose name another row takes must move out of the way first. Phase 0 (only when
///   something must move) renames those to a unique `__arke_rename_<pid>_<n>__` name with
///   `staged = true`; that is what decouples swaps and chains.
/// - The final phases rename every changed row from its original or temporary path to its final
///   name. When a renamed folder contains another renamed entry, the phases are split by folder
///   depth, deepest first, so children move before their ancestors.
/// - A failing phase aborts the later ones; the caller rolls back what it staged.
///
/// Undo mapping: staged steps are not part of the undo record, and since a rename never changes
/// the folder, a final step's original location is its own folder with the pre-batch name.
pub fn plan_execution(changes: &[(PathBuf, String)], siblings: &Siblings) -> Vec<RenamePhase> {
    plan_with_pid(changes, siblings, std::process::id())
}

/// [`plan_execution`] with the process id given, so a test can predict the temporary names.
fn plan_with_pid(changes: &[(PathBuf, String)], siblings: &Siblings, pid: u32) -> Vec<RenamePhase> {
    let planned: Vec<Planned> = changes
        .iter()
        .map(|(from, to_name)| {
            let parent = parent_of(from);
            Planned {
                from: from.clone(),
                key: lower_path(&path::normalize(from)),
                target: lower_path(&parent.join(to_name)),
                parent_key: lower_path(&parent),
                to_name: to_name.clone(),
                parent,
            }
        })
        .collect();
    let by_key: HashMap<&Path, &Planned> = planned.iter().map(|p| (p.key.as_path(), p)).collect();
    let mut vacating: HashSet<&Path> = HashSet::new();
    for p in &planned {
        // A pure case change takes its own name, so nothing has to move for it.
        if p.key == p.target {
            continue;
        }
        if let Some(source) = by_key.get(p.target.as_path()) {
            vacating.insert(source.key.as_path());
        }
    }

    let mut phases: Vec<RenamePhase> = Vec::new();
    let mut temps: HashMap<&Path, PathBuf> = HashMap::new();
    if !vacating.is_empty() {
        let mut order: Vec<&Planned> = planned
            .iter()
            .filter(|p| vacating.contains(p.key.as_path()))
            .collect();
        // Deepest folder first, so a child moves before an ancestor that would hide it.
        order.sort_by_key(|p| Reverse(path_depth(&p.parent)));
        let mut chosen: HashMap<PathBuf, HashSet<String>> = HashMap::new();
        let mut staged = Vec::with_capacity(order.len());
        for (n, p) in order.iter().enumerate() {
            let targets: HashSet<String> = planned
                .iter()
                .filter(|q| q.parent_key == p.parent_key)
                .map(|q| q.to_name.to_lowercase())
                .collect();
            let taken = chosen.entry(p.parent.clone()).or_default();
            let base = format!("__arke_rename_{pid}_{n}__");
            let name = path::unique_name(&base, |candidate| {
                taken.contains(candidate)
                    || targets.contains(candidate)
                    || siblings.contains(&p.parent, candidate)
            });
            taken.insert(name.to_lowercase());
            temps.insert(p.key.as_path(), p.parent.join(&name));
            staged.push(RenameStep {
                from: p.from.clone(),
                to_name: name,
                staged: true,
            });
        }
        phases.push(staged);
    }

    let finals: Vec<RenameStep> = planned
        .iter()
        .map(|p| RenameStep {
            from: match temps.get(p.key.as_path()) {
                Some(temp) => temp.clone(),
                None => p.from.clone(),
            },
            to_name: p.to_name.clone(),
            staged: false,
        })
        .collect();
    let nested = planned.iter().any(|outer| {
        planned
            .iter()
            .any(|inner| inner.parent_key.starts_with(&outer.key))
    });
    if nested {
        let mut by_depth: BTreeMap<usize, RenamePhase> = BTreeMap::new();
        for (step, p) in finals.into_iter().zip(&planned) {
            by_depth
                .entry(path_depth(&p.parent))
                .or_default()
                .push(step);
        }
        // Deepest folders first: a child must move before the folder that holds it is renamed.
        phases.extend(by_depth.into_values().rev());
    } else if !finals.is_empty() {
        phases.push(finals);
    }
    phases
}

/// One planned change, kept in the forms the planner compares: lowercased paths and the
/// normalized folder.
struct Planned {
    /// Source path as the caller gave it.
    from: PathBuf,
    /// Normalized folder holding the entry.
    parent: PathBuf,
    /// [`Planned::parent`] lowercased, for the folder prefix tests.
    parent_key: PathBuf,
    /// Source path, normalized and lowercased.
    key: PathBuf,
    /// Final path, lowercased.
    target: PathBuf,
    /// Final file name.
    to_name: String,
}

impl NumberSpec {
    /// The number of row `index` (0 based), with `start` and `step` clamped.
    pub fn value(&self, index: usize) -> i64 {
        let index = i64::try_from(index).unwrap_or(i64::MAX);
        self.start
            .max(0)
            .saturating_add(self.step.max(1).saturating_mul(index))
    }

    /// The number of row `index` as text, in [`NumberSpec::style`].
    pub fn format(&self, index: usize) -> String {
        let value = self.value(index);
        match self.style {
            NumberStyle::Arabic => {
                let width = self.width.min(MAX_PAD_WIDTH);
                if width == 0 {
                    value.to_string()
                } else {
                    format!("{value:0>width$}")
                }
            }
            NumberStyle::LowerAlpha => alpha(value),
            NumberStyle::UpperAlpha => alpha(value).to_uppercase(),
            NumberStyle::ChineseLower => chinese(value),
        }
    }
}

impl Default for NumberSpec {
    fn default() -> Self {
        Self {
            start: 1,
            step: 1,
            width: 0,
            style: NumberStyle::Arabic,
        }
    }
}

/// Target names after a chain of find/replace rules; the first rule that does not compile wins.
fn find_replace_names(
    items: &[RenameItem],
    cfg: &FindReplaceConfig,
) -> Result<Vec<String>, RegexFailure> {
    let compiled = cfg
        .rules
        .iter()
        .enumerate()
        .map(|(index, rule)| compile_rule(index, rule))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(items
        .iter()
        .map(|item| {
            let (stem, ext) = split_name(&item.name, item.is_dir);
            let mut text = if cfg.include_extension {
                item.name.clone()
            } else {
                stem.to_owned()
            };
            for (rule, regex) in cfg.rules.iter().zip(&compiled) {
                let Some(regex) = regex else {
                    continue;
                };
                text = if rule.use_regex {
                    // Regex mode expands `$1`; text mode inserts the replacement as typed.
                    regex.replace_all(&text, rule.replace.as_str()).into_owned()
                } else {
                    regex
                        .replace_all(&text, regex::NoExpand(rule.replace.as_str()))
                        .into_owned()
                };
            }
            let text = match cfg.case_transform {
                CaseTransform::None => text,
                case => apply_case(&text, case),
            };
            if cfg.include_extension {
                text
            } else {
                format!("{text}{ext}")
            }
        })
        .collect())
}

/// Compiles one rule; `None` when the rule finds nothing and so changes nothing.
fn compile_rule(index: usize, rule: &FindReplaceRule) -> Result<Option<Regex>, RegexFailure> {
    if rule.find.is_empty() {
        return Ok(None);
    }
    let pattern = if rule.use_regex {
        rule.find.clone()
    } else {
        regex::escape(&rule.find)
    };
    match RegexBuilder::new(&pattern)
        .case_insensitive(!rule.case_sensitive)
        .build()
    {
        Ok(regex) => Ok(Some(regex)),
        Err(error) => Err(RegexFailure {
            rule: index,
            pattern,
            message: error.to_string(),
        }),
    }
}

/// Applies one case transform to a piece of text.
fn apply_case(text: &str, case: CaseTransform) -> String {
    match case {
        CaseTransform::None => text.to_owned(),
        CaseTransform::Lowercase => text.to_lowercase(),
        CaseTransform::Uppercase => text.to_uppercase(),
        CaseTransform::TitleCase => {
            let mut out = String::with_capacity(text.len());
            let mut word_start = true;
            for c in text.chars() {
                if c.is_whitespace() || c == '-' || c == '_' {
                    word_start = true;
                    out.push(c);
                } else if word_start {
                    out.extend(c.to_uppercase());
                    word_start = false;
                } else {
                    out.push(c);
                }
            }
            out
        }
    }
}

/// Target names after inserting content into each item.
fn insert_names(items: &[RenameItem], cfg: &InsertConfig, ctx: &EvalContext) -> Vec<String> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let content = match &cfg.content {
                InsertContent::Text(text) => text.clone(),
                InsertContent::Sequence(spec) => spec.format(index),
                InsertContent::Metadata(field) => metadata(*field, item, ctx),
            };
            let (stem, _) = split_name(&item.name, item.is_dir);
            let at = insert_offset(&item.name, stem.len(), cfg.position);
            let mut name = String::with_capacity(item.name.len() + content.len());
            name.push_str(&item.name[..at]);
            name.push_str(&content);
            name.push_str(&item.name[at..]);
            name
        })
        .collect()
}

/// Byte offset in `name` where [`InsertPosition`] puts the content. `stem_len` is the byte
/// length of the main name, which is always a prefix of `name`.
fn insert_offset(name: &str, stem_len: usize, position: InsertPosition) -> usize {
    match position {
        InsertPosition::Start => 0,
        InsertPosition::End {
            include_extension: true,
        } => name.len(),
        InsertPosition::End {
            include_extension: false,
        } => stem_len,
        InsertPosition::At { after, from_end } => {
            let stem = &name[..stem_len];
            let chars = stem.chars().count();
            let index = if from_end {
                chars.saturating_sub(after)
            } else {
                after.min(chars)
            };
            stem.char_indices()
                .nth(index)
                .map_or(stem_len, |(at, _)| at)
        }
    }
}

/// One metadata field of one item; a value it does not have is empty.
fn metadata(field: MetadataField, item: &RenameItem, ctx: &EvalContext) -> String {
    match field {
        MetadataField::ModifiedDate => local_date(item.modified, ctx)
            .map_or_else(String::new, |t| {
                format!("{:04}{:02}{:02}", t.year(), t.month(), t.day())
            }),
        MetadataField::ModifiedDateTime => {
            local_date(item.modified, ctx).map_or_else(String::new, |t| {
                format!(
                    "{:04}{:02}{:02}{:02}{:02}{:02}",
                    t.year(),
                    t.month(),
                    t.day(),
                    t.hour(),
                    t.minute(),
                    t.second()
                )
            })
        }
        MetadataField::CreatedDate => local_date(item.created, ctx).map_or_else(String::new, |t| {
            format!("{:04}{:02}{:02}", t.year(), t.month(), t.day())
        }),
        MetadataField::ParentFolder => item
            .path
            .parent()
            .and_then(Path::file_name)
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        MetadataField::Extension => split_name(&item.name, item.is_dir)
            .1
            .strip_prefix('.')
            .unwrap_or_default()
            .to_owned(),
    }
}

/// A file time as a local civil date and time, using the caller's UTC offset.
fn local_date(time: Option<SystemTime>, ctx: &EvalContext) -> Option<jiff::civil::DateTime> {
    let time = time?;
    let seconds = match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
    };
    let zone = jiff::tz::Offset::from_seconds(ctx.utc_offset)
        .map_or(jiff::tz::TimeZone::UTC, jiff::tz::TimeZone::fixed);
    let timestamp = jiff::Timestamp::from_second(seconds).ok()?;
    Some(timestamp.to_zoned(zone).datetime())
}

/// Target names after renumbering: the whole main name becomes `prefix + number + suffix`.
fn numbering_names(items: &[RenameItem], cfg: &NumberingConfig) -> Vec<String> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let (_, ext) = split_name(&item.name, item.is_dir);
            format!(
                "{}{}{}{ext}",
                cfg.prefix,
                cfg.number.format(index),
                cfg.suffix
            )
        })
        .collect()
}

/// Checks every target name and gives each row its status (see [`preview`] for the priority).
fn validate(items: &[RenameItem], names: &[String], siblings: &Siblings) -> Vec<PreviewRow> {
    // Folders compare case insensitively, like every other Windows name.
    let folders: Vec<PathBuf> = items
        .iter()
        .map(|item| lower_path(&parent_of(&item.path)))
        .collect();
    // One id per distinct folder: names only clash inside one folder.
    let mut folder_ids: HashMap<&Path, usize> = HashMap::new();
    let mut row_folder = Vec::with_capacity(items.len());
    for folder in &folders {
        let next = folder_ids.len();
        row_folder.push(*folder_ids.entry(folder.as_path()).or_insert(next));
    }
    let new_lower: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    let old_lower: Vec<String> = items.iter().map(|item| item.name.to_lowercase()).collect();
    // How often each final name appears in a folder, and the names this batch moves away from.
    let mut counts: Vec<HashMap<&str, usize>> = vec![HashMap::new(); folder_ids.len()];
    let mut leaving: Vec<HashSet<&str>> = vec![HashSet::new(); folder_ids.len()];
    for (row, folder) in row_folder.iter().enumerate() {
        *counts[*folder].entry(new_lower[row].as_str()).or_insert(0) += 1;
        if new_lower[row] != old_lower[row] {
            leaving[*folder].insert(old_lower[row].as_str());
        }
    }
    items
        .iter()
        .enumerate()
        .map(|(row, item)| {
            let folder = row_folder[row];
            let target = new_lower[row].as_str();
            let status = if names[row] == item.name {
                // An unchanged row can never carry an error of its own, whatever it is called.
                RowStatus::Unchanged
            } else if let Err(error) = path::validate_file_name(&names[row]) {
                RowStatus::InvalidName(error)
            } else if counts[folder].get(target).is_some_and(|count| *count > 1) {
                RowStatus::ConflictDuplicateBatch
            } else if old_lower[row] != target
                && !leaving[folder].contains(target)
                && siblings.has(&folders[row], target)
            {
                // Taken by an entry that stays: not by this batch leaving the name, and not the
                // row's own case-only change.
                RowStatus::ConflictExisting
            } else {
                RowStatus::Changed
            };
            PreviewRow {
                id: item.id,
                old_name: item.name.clone(),
                new_name: names[row].clone(),
                status,
            }
        })
        .collect()
}

/// The normalized folder of a path; the empty path stands for "no folder".
fn parent_of(file: &Path) -> PathBuf {
    file.parent().map_or_else(PathBuf::new, path::normalize)
}

/// A path that compares case insensitively, the way Windows names do.
fn lower_path(path: &Path) -> PathBuf {
    PathBuf::from(path.as_os_str().to_string_lossy().to_lowercase())
}

/// How many path components a folder has; a deeper folder is renamed first.
fn path_depth(folder: &Path) -> usize {
    folder.components().count()
}

/// The clipboard split on `\r\n`, `\n` and `\r`.
fn clipboard_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['\r', '\n']) {
        lines.push(&rest[..at]);
        let skip = if rest[at..].starts_with("\r\n") { 2 } else { 1 };
        rest = &rest[at + skip..];
    }
    lines.push(rest);
    lines
}

/// `1` -> `a`, `26` -> `z`, `27` -> `aa`: bijective base 26, never below `a`.
fn alpha(value: i64) -> String {
    let mut n = value.max(1).cast_unsigned();
    let mut bytes = Vec::new();
    while n > 0 {
        bytes.push(b'a' + u8::try_from((n - 1) % 26).unwrap_or(0));
        n = (n - 1) / 26;
    }
    bytes.reverse();
    String::from_utf8(bytes).unwrap_or_default()
}

/// Chinese lowercase numerals (`一`, `十`, `百`, ...) up to [`MAX_CHINESE`], Arabic above.
fn chinese(value: i64) -> String {
    if !(0..=MAX_CHINESE).contains(&value) {
        return value.to_string();
    }
    let n = value.cast_unsigned();
    if n == 0 {
        return CHINESE_DIGITS[0].to_owned();
    }
    // Ones, ten-thousands and hundred-millions, the groups Chinese counts in.
    let groups = [n % 10_000, n / 10_000 % 10_000, n / 100_000_000 % 10_000];
    let mut out = String::new();
    let mut pending_zero = false;
    for place in (0..3).rev() {
        let group = groups[place];
        if group == 0 {
            pending_zero |= !out.is_empty();
            continue;
        }
        if !out.is_empty() && (pending_zero || group < 1000) {
            out.push_str(CHINESE_DIGITS[0]);
        }
        pending_zero = false;
        out.push_str(&chinese_group(group));
        out.push_str(CHINESE_GROUP_UNITS[place]);
    }
    // "一十" at the front reads as "十" (10, 100_000, 1_000_000_000, ...).
    match out.strip_prefix("\u{4e00}\u{5341}") {
        Some(rest) => format!("\u{5341}{rest}"),
        None => out,
    }
}

/// One four-digit group: `1234` -> `一千二百三十四`, `1004` -> `一千零四`.
fn chinese_group(n: u64) -> String {
    let digits = [(n / 1000) % 10, (n / 100) % 10, (n / 10) % 10, n % 10];
    let mut out = String::new();
    let mut gap = false;
    for (place, &digit) in digits.iter().enumerate() {
        if digit == 0 {
            gap = !out.is_empty() && digits[place + 1..].iter().any(|&d| d != 0);
            continue;
        }
        if gap {
            out.push_str(CHINESE_DIGITS[0]);
            gap = false;
        }
        let index = usize::try_from(digit).unwrap_or(0);
        out.push_str(CHINESE_DIGITS[index]);
        out.push_str(CHINESE_UNITS[place]);
    }
    out
}

// Escaped CJK: this is numbering data, not UI text, and non-ASCII literals are kept out of the
// source (`ui_text_comes_from_locales` in the app's tests).

/// The Chinese numerals `0` to `9`.
const CHINESE_DIGITS: [&str; 10] = [
    "\u{96f6}", "\u{4e00}", "\u{4e8c}", "\u{4e09}", "\u{56db}", "\u{4e94}", "\u{516d}", "\u{4e03}",
    "\u{516b}", "\u{4e5d}",
];

/// The units inside one four-digit group, largest first.
const CHINESE_UNITS: [&str; 4] = ["\u{5343}", "\u{767e}", "\u{5341}", ""];

/// The units after a group of four digits: ones, ten-thousands, hundred-millions.
const CHINESE_GROUP_UNITS: [&str; 3] = ["", "\u{4e07}", "\u{4ebf}"];

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// 2023-11-14T22:13:20Z.
    const STAMP: Duration = Duration::from_secs(1_700_000_000);

    fn file(id: u64, folder: &str, name: &str) -> RenameItem {
        RenameItem {
            id,
            path: Path::new(folder).join(name),
            name: name.to_owned(),
            is_dir: false,
            size: 0,
            modified: None,
            created: None,
        }
    }

    fn folder(id: u64, parent: &str, name: &str) -> RenameItem {
        RenameItem {
            is_dir: true,
            ..file(id, parent, name)
        }
    }

    fn siblings(folder: &str, names: &[&str]) -> Siblings {
        let mut siblings = Siblings::new();
        siblings.add_folder(Path::new(folder), names.iter().map(|n| (*n).to_owned()));
        siblings
    }

    fn targets(items: &[RenameItem], rule: &RenameRule) -> Vec<String> {
        target_names(items, rule, &Edits::new(), &EvalContext::default()).unwrap()
    }

    fn find_replace(rules: &[(&str, &str, bool, bool)], include_extension: bool) -> RenameRule {
        RenameRule::FindReplace(FindReplaceConfig {
            rules: rules
                .iter()
                .map(
                    |(find, replace, use_regex, case_sensitive)| FindReplaceRule {
                        find: (*find).to_owned(),
                        replace: (*replace).to_owned(),
                        use_regex: *use_regex,
                        case_sensitive: *case_sensitive,
                    },
                )
                .collect(),
            include_extension,
            case_transform: CaseTransform::None,
        })
    }

    fn one(name: &str, rule: &RenameRule) -> String {
        targets(&[file(1, "dir", name)], rule).remove(0)
    }

    fn numbers(start: i64, style: NumberStyle) -> String {
        NumberSpec {
            start,
            step: 1,
            width: 0,
            style,
        }
        .format(0)
    }

    #[test]
    fn names_split_like_the_rename_box() {
        assert_eq!(split_name("report.tar.gz", false), ("report.tar", ".gz"));
        assert_eq!(split_name(".gitignore", false), (".gitignore", ""));
        assert_eq!(split_name("notes", false), ("notes", ""));
        assert_eq!(split_name("photos", true), ("photos", ""));
        // A folder keeps dots in its name: no extension either way.
        assert_eq!(split_name("a.b", true), ("a.b", ""));
        assert_eq!(split_name("a.", false), ("a", "."));
    }

    #[test]
    fn find_replace_replaces_in_the_main_name_only() {
        let rule = find_replace(&[("a", "b", false, true)], false);
        assert_eq!(one("banana.txt", &rule), "bbnbnb.txt");
        assert_eq!(one("nothing.txt", &rule), "nothing.txt");
        // The dot of the extension is not text to replace.
        let dot = find_replace(&[(".", "-", false, true)], false);
        assert_eq!(one("a.b.txt", &dot), "a-b.txt");
        // Folders have no extension, so the whole name is the working text.
        let folder_rule = find_replace(&[("a", "x", false, true)], false);
        assert_eq!(
            targets(&[folder(1, "dir", "a.b")], &folder_rule),
            vec!["x.b"]
        );
    }

    #[test]
    fn find_replace_expands_captures_only_in_regex_mode() {
        let regex = find_replace(&[("(\\d+)-(\\d+)", "$2.$1", true, true)], false);
        assert_eq!(one("take12-34.txt", &regex), "take34.12.txt");
        let literal = find_replace(&[("(\\d+)", "$1", false, true)], false);
        assert_eq!(one("take12.txt", &literal), "take12.txt");
    }

    #[test]
    fn find_replace_honours_case_sensitivity() {
        let sensitive = find_replace(&[("A", "x", false, true)], false);
        assert_eq!(one("aAa.txt", &sensitive), "axa.txt");
        let insensitive = find_replace(&[("A", "x", false, false)], false);
        assert_eq!(one("aAa.txt", &insensitive), "xxx.txt");
    }

    #[test]
    fn find_replace_uses_the_extension_only_when_asked() {
        let stem_only = find_replace(&[("txt", "md", false, true)], false);
        assert_eq!(one("a.txt", &stem_only), "a.txt");
        let with_extension = find_replace(&[("txt", "md", false, true)], true);
        assert_eq!(one("a.txt", &with_extension), "a.md");
    }

    #[test]
    fn find_replace_chains_rules_in_order() {
        let rule = find_replace(&[("a", "b", false, true), ("b", "c", false, true)], false);
        assert_eq!(one("aaa.txt", &rule), "ccc.txt");
        // The other order keeps the "b" the second rule would have replaced.
        let reversed = find_replace(&[("b", "c", false, true), ("a", "b", false, true)], false);
        assert_eq!(one("aaa.txt", &reversed), "bbb.txt");
    }

    #[test]
    fn find_replace_applies_one_case_transform_after_all_rules() {
        let mut rule = find_replace(&[("a", "b", false, true)], false);
        if let RenameRule::FindReplace(cfg) = &mut rule {
            cfg.case_transform = CaseTransform::Uppercase;
        }
        // The rules run first, then the whole result is uppercased once.
        assert_eq!(one("banana.txt", &rule), "BBNBNB.txt");
        if let RenameRule::FindReplace(cfg) = &mut rule {
            cfg.case_transform = CaseTransform::Lowercase;
        }
        assert_eq!(one("BaNaNa.txt", &rule), "bbnbnb.txt");
    }

    #[test]
    fn case_transform_runs_after_the_last_rule() {
        let transformed = |transform| {
            let mut rule = find_replace(&[], false);
            if let RenameRule::FindReplace(cfg) = &mut rule {
                cfg.case_transform = transform;
            }
            rule
        };
        assert_eq!(
            one("banana.txt", &transformed(CaseTransform::None)),
            "banana.txt"
        );
        assert_eq!(
            one("BaNaNa.txt", &transformed(CaseTransform::Lowercase)),
            "banana.txt"
        );
        assert_eq!(
            one("banana.txt", &transformed(CaseTransform::Uppercase)),
            "BANANA.txt"
        );
        // Words end at whitespace, `-` and `_`; other letters keep their case.
        assert_eq!(
            one(
                "hello world-foo_bar bAz.txt",
                &transformed(CaseTransform::TitleCase)
            ),
            "Hello World-Foo_Bar BAz.txt"
        );
    }

    #[test]
    fn find_replace_without_rules_keeps_names() {
        let rule = find_replace(&[], true);
        assert_eq!(one("a.txt", &rule), "a.txt");
    }

    #[test]
    fn broken_regex_flags_every_row() {
        let rule = find_replace(&[("[a-", "", true, true)], false);
        let items = [file(1, "dir", "a.txt"), file(2, "dir", "b.txt")];
        let out = preview(
            &items,
            &rule,
            &Edits::new(),
            &siblings("dir", &["a.txt", "b.txt"]),
            &EvalContext::default(),
        );
        let failure = out.regex_error.as_ref().unwrap();
        assert_eq!(failure.rule, 0);
        assert_eq!(failure.pattern, "[a-");
        assert!(out.rows.iter().all(|r| r.status == RowStatus::RegexError));
        assert!(out.rows.iter().all(|r| r.new_name == r.old_name));
        assert_eq!(out.error_count(), 2);
    }

    #[test]
    fn insert_puts_text_at_every_position() {
        let at = |after, from_end| {
            one(
                "report.txt",
                &RenameRule::Insert(InsertConfig {
                    content: InsertContent::Text("X".to_owned()),
                    position: InsertPosition::At { after, from_end },
                }),
            )
        };
        assert_eq!(
            one(
                "report.txt",
                &RenameRule::Insert(InsertConfig {
                    content: InsertContent::Text("X".to_owned()),
                    position: InsertPosition::Start,
                })
            ),
            "Xreport.txt"
        );
        assert_eq!(at(0, false), "Xreport.txt");
        assert_eq!(at(2, false), "reXport.txt");
        assert_eq!(at(6, false), "reportX.txt");
        // Out of range clamps instead of panicking.
        assert_eq!(at(99, false), "reportX.txt");
        assert_eq!(at(0, true), "reportX.txt");
        assert_eq!(at(3, true), "repXort.txt");
        assert_eq!(at(99, true), "Xreport.txt");
        assert_eq!(
            one(
                "report.txt",
                &RenameRule::Insert(InsertConfig {
                    content: InsertContent::Text("X".to_owned()),
                    position: InsertPosition::End {
                        include_extension: false,
                    },
                })
            ),
            "reportX.txt"
        );
        assert_eq!(
            one(
                "report.txt",
                &RenameRule::Insert(InsertConfig {
                    content: InsertContent::Text("X".to_owned()),
                    position: InsertPosition::End {
                        include_extension: true,
                    },
                })
            ),
            "report.txtX"
        );
        // Positions count Unicode scalars, never bytes.
        assert_eq!(
            one(
                "文件.txt",
                &RenameRule::Insert(InsertConfig {
                    content: InsertContent::Text("X".to_owned()),
                    position: InsertPosition::At {
                        after: 1,
                        from_end: false,
                    },
                })
            ),
            "文X件.txt"
        );
    }

    #[test]
    fn insert_writes_sequence_numbers() {
        let items = [file(1, "dir", "a.txt"), file(2, "dir", "b.txt")];
        let rule = RenameRule::Insert(InsertConfig {
            content: InsertContent::Sequence(NumberSpec {
                start: 0,
                step: 1,
                width: 2,
                style: NumberStyle::Arabic,
            }),
            position: InsertPosition::Start,
        });
        assert_eq!(targets(&items, &rule), vec!["00a.txt", "01b.txt"]);
    }

    #[test]
    fn insert_reads_metadata() {
        let mut item = file(1, "photos", "a.txt");
        item.modified = Some(SystemTime::UNIX_EPOCH + STAMP);
        // Inserts the field at the start of the main name, in the given zone.
        let inserted = |item: &RenameItem, field, ctx: &EvalContext| {
            target_names(
                std::slice::from_ref(item),
                &RenameRule::Insert(InsertConfig {
                    content: InsertContent::Metadata(field),
                    position: InsertPosition::Start,
                }),
                &Edits::new(),
                ctx,
            )
            .unwrap()
            .remove(0)
        };
        let utc = EvalContext::default();
        // UTC unless told otherwise; folders and missing times insert nothing.
        assert_eq!(
            inserted(&item, MetadataField::ModifiedDate, &utc),
            "20231114a.txt"
        );
        assert_eq!(
            inserted(&item, MetadataField::ModifiedDateTime, &utc),
            "20231114221320a.txt"
        );
        assert_eq!(inserted(&item, MetadataField::CreatedDate, &utc), "a.txt");
        item.created = Some(SystemTime::UNIX_EPOCH + STAMP);
        let east = EvalContext {
            utc_offset: 8 * 3600,
        };
        // +08:00 rolls the local date over to the next day.
        assert_eq!(
            inserted(&item, MetadataField::CreatedDate, &east),
            "20231115a.txt"
        );
        assert_eq!(
            inserted(&item, MetadataField::ParentFolder, &utc),
            "photosa.txt"
        );
        assert_eq!(inserted(&item, MetadataField::Extension, &utc), "txta.txt");
        // Folders have no extension to insert.
        assert_eq!(
            inserted(&folder(2, "photos", "sub"), MetadataField::Extension, &utc),
            "sub"
        );
    }

    #[test]
    fn numbering_keeps_the_extension_and_counts_in_list_order() {
        let items = [file(1, "dir", "a.txt"), file(2, "dir", "b.md")];
        let rule = RenameRule::Numbering(NumberingConfig {
            prefix: "p".to_owned(),
            suffix: "-s".to_owned(),
            number: NumberSpec {
                start: 1,
                step: 2,
                width: 0,
                style: NumberStyle::Arabic,
            },
        });
        assert_eq!(targets(&items, &rule), vec!["p1-s.txt", "p3-s.md"]);
        // Folders keep no extension.
        assert_eq!(
            targets(&[folder(3, "dir", "sub")], &rule),
            vec!["p1-s".to_owned()]
        );
    }

    #[test]
    fn numbering_pads_only_arabic_digits() {
        assert_eq!(
            NumberSpec {
                start: 7,
                step: 1,
                width: 3,
                style: NumberStyle::Arabic,
            }
            .format(0),
            "007"
        );
        assert_eq!(
            NumberSpec {
                start: 7,
                step: 1,
                width: 3,
                style: NumberStyle::LowerAlpha,
            }
            .format(0),
            "g"
        );
    }

    #[test]
    fn numbering_letters_are_bijective_base_26() {
        for (value, text) in [
            (1, "a"),
            (2, "b"),
            (26, "z"),
            (27, "aa"),
            (52, "az"),
            (53, "ba"),
        ] {
            assert_eq!(numbers(value, NumberStyle::LowerAlpha), text);
        }
        assert_eq!(numbers(1, NumberStyle::UpperAlpha), "A");
        assert_eq!(numbers(27, NumberStyle::UpperAlpha), "AA");
        // Below 1 the series restarts at "a" instead of producing nothing.
        assert_eq!(numbers(0, NumberStyle::LowerAlpha), "a");
    }

    #[test]
    fn numbering_chinese_numerals_and_fallback() {
        for (value, text) in [
            (0, "零"),
            (1, "一"),
            (9, "九"),
            (10, "十"),
            (11, "十一"),
            (19, "十九"),
            (20, "二十"),
            (100, "一百"),
            (101, "一百零一"),
            (110, "一百一十"),
            (1000, "一千"),
            (1002, "一千零二"),
            (1010, "一千零一十"),
            (10_000, "一万"),
            (10_001, "一万零一"),
            (100_000, "十万"),
            (100_000_000, "一亿"),
            (100_000_001, "一亿零一"),
            (9_999_999_999, "九十九亿九千九百九十九万九千九百九十九"),
        ] {
            assert_eq!(numbers(value, NumberStyle::ChineseLower), text, "{value}");
        }
        // Above the range the number stays Arabic.
        assert_eq!(
            numbers(10_000_000_000, NumberStyle::ChineseLower),
            "10000000000"
        );
    }

    #[test]
    fn numbering_clamps_start_and_step() {
        let spec = NumberSpec {
            start: -5,
            step: 0,
            width: 0,
            style: NumberStyle::Arabic,
        };
        assert_eq!(spec.format(0), "0");
        assert_eq!(spec.format(3), "3");
    }

    #[test]
    fn manual_uses_the_typed_names_verbatim() {
        let items = [file(1, "dir", "a.txt"), file(2, "dir", "b.txt")];
        let mut edits = Edits::new();
        edits.insert(2, "typed".to_owned());
        let names =
            target_names(&items, &RenameRule::Manual, &edits, &EvalContext::default()).unwrap();
        // No extension is added to what the user typed.
        assert_eq!(names, vec!["a.txt", "typed"]);
    }

    #[test]
    fn paste_fills_whole_names_downwards() {
        let items = (1..=5)
            .map(|id| file(id, "dir", "a.txt"))
            .collect::<Vec<_>>();
        let mut edits = Edits::new();
        // CRLF, one extra line past the end and Excel's trailing empty line.
        let filled = apply_multiline_paste(&items, &mut edits, 1, "one.txt\r\ntwo.md\r\n\r\n");
        assert_eq!(filled, 2);
        assert_eq!(edits.get(1), None);
        assert_eq!(edits.get(2), Some("one.txt"));
        assert_eq!(edits.get(3), Some("two.md"));
        assert_eq!(edits.get(4), None);
        // A short clipboard fills only the rows it has lines for.
        let filled = apply_multiline_paste(&items, &mut edits, 3, "three.txt");
        assert_eq!(filled, 1);
        assert_eq!(edits.get(4), Some("three.txt"));
        assert_eq!(edits.get(5), None);
        // A long one stops at the last row.
        let long = "1\n2\n3\n4\n5\n6\n7";
        let filled = apply_multiline_paste(&items, &mut edits, 0, long);
        assert_eq!(filled, 5);
        assert_eq!(edits.get(5), Some("5"));
        // A lone CR separates lines too, and an inner empty line stays an empty name.
        let mut edits = Edits::new();
        assert_eq!(apply_multiline_paste(&items, &mut edits, 0, "a\rb\r\r"), 2);
        assert_eq!(edits.get(1), Some("a"));
        assert_eq!(edits.get(2), Some("b"));
        // A paste past the end changes nothing.
        let mut edits = Edits::new();
        assert_eq!(apply_multiline_paste(&items, &mut edits, 9, "x"), 0);
        assert!(edits.is_empty());
    }

    #[test]
    fn paste_lines_split_on_every_line_break() {
        assert_eq!(paste_lines("a\r\nb\nc\rd"), vec!["a", "b", "c", "d"]);
        // Trailing empty lines go, inner ones stay.
        assert_eq!(paste_lines("a\n\nb\n\n"), vec!["a", "", "b"]);
        assert_eq!(paste_lines(""), Vec::<String>::new());
        assert_eq!(paste_lines("one"), vec!["one"]);
    }

    #[test]
    fn reset_brings_the_current_names_back() {
        let items = [file(1, "dir", "a.txt"), file(2, "dir", "b.txt")];
        let mut edits = Edits::new();
        apply_multiline_paste(&items, &mut edits, 0, "x\ny");
        assert_eq!(edits.len(), 2);
        reset_row(&mut edits, 1);
        assert_eq!(edits.get(1), None);
        assert_eq!(edits.get(2), Some("y"));
        reset_all(&mut edits);
        assert!(edits.is_empty());
    }

    #[test]
    fn sort_follows_the_chosen_column() {
        let mut items = vec![file(3, "dir", "file10.txt"), file(1, "dir", "file2.txt")];
        sort_items(&mut items, RenameSort::Initial);
        assert_eq!(items[0].id, 3);
        // Natural order puts file2 before file10.
        sort_items(&mut items, RenameSort::NameAsc);
        assert_eq!(items[0].id, 1);
        sort_items(&mut items, RenameSort::NameDesc);
        assert_eq!(items[0].id, 3);
        items[0].size = 5;
        items[1].size = 9;
        sort_items(&mut items, RenameSort::SizeDesc);
        assert_eq!(items[0].size, 9);
        items[0].modified = Some(SystemTime::UNIX_EPOCH + STAMP);
        items[1].modified = Some(SystemTime::UNIX_EPOCH);
        sort_items(&mut items, RenameSort::ModifiedAsc);
        assert_eq!(items[0].modified, Some(SystemTime::UNIX_EPOCH));
        sort_items(&mut items, RenameSort::ModifiedDesc);
        assert_eq!(items[0].modified, Some(SystemTime::UNIX_EPOCH + STAMP));
    }

    #[test]
    fn unchanged_rows_never_carry_their_own_error() {
        // A name that would be invalid if it were new, and neighbours that clash with it.
        let items = [file(1, "dir", "a?b.txt"), file(2, "dir", "keep.txt")];
        let out = preview(
            &items,
            &RenameRule::Manual,
            &Edits::new(),
            &siblings("dir", &["a?b.txt", "keep.txt"]),
            &EvalContext::default(),
        );
        assert!(out.rows.iter().all(|r| r.status == RowStatus::Unchanged));
        assert_eq!(out.error_count(), 0);
        assert!(out.renames(&items).is_empty());
    }

    #[test]
    fn changed_row_hitting_an_unchanged_row_is_a_duplicate() {
        let items = [file(1, "dir", "a.txt"), file(2, "dir", "b.txt")];
        let mut edits = Edits::new();
        edits.insert(2, "a.txt".to_owned());
        let out = preview(
            &items,
            &RenameRule::Manual,
            &edits,
            &siblings("dir", &["a.txt", "b.txt"]),
            &EvalContext::default(),
        );
        assert_eq!(out.rows[0].status, RowStatus::Unchanged);
        assert_eq!(out.rows[1].status, RowStatus::ConflictDuplicateBatch);
        assert_eq!(out.error_count(), 1);
        assert_eq!(out.changed_count(), 0);
    }

    #[test]
    fn changed_row_hitting_a_bystander_is_a_conflict() {
        let items = [file(1, "dir", "b.txt")];
        let mut edits = Edits::new();
        edits.insert(1, "taken.txt".to_owned());
        let out = preview(
            &items,
            &RenameRule::Manual,
            &edits,
            &siblings("dir", &["b.txt", "taken.txt"]),
            &EvalContext::default(),
        );
        assert_eq!(out.rows[0].status, RowStatus::ConflictExisting);
    }

    #[test]
    fn targets_this_batch_leaves_are_free() {
        // a <=> b and 1 -> 2 -> 3 both move into names the batch itself gives up.
        let items = [
            file(1, "dir", "a.txt"),
            file(2, "dir", "b.txt"),
            file(3, "dir", "1.txt"),
            file(4, "dir", "2.txt"),
        ];
        let mut edits = Edits::new();
        edits.insert(1, "b.txt".to_owned());
        edits.insert(2, "a.txt".to_owned());
        edits.insert(3, "2.txt".to_owned());
        edits.insert(4, "3.txt".to_owned());
        let out = preview(
            &items,
            &RenameRule::Manual,
            &edits,
            &siblings("dir", &["a.txt", "b.txt", "1.txt", "2.txt"]),
            &EvalContext::default(),
        );
        assert!(
            out.rows.iter().all(|r| r.status == RowStatus::Changed),
            "{:?}",
            out.rows
        );
    }

    #[test]
    fn a_case_only_change_is_allowed() {
        let items = [file(1, "dir", "A.txt")];
        let mut edits = Edits::new();
        edits.insert(1, "a.txt".to_owned());
        let out = preview(
            &items,
            &RenameRule::Manual,
            &edits,
            &siblings("dir", &["A.txt"]),
            &EvalContext::default(),
        );
        assert_eq!(out.rows[0].status, RowStatus::Changed);
        assert_eq!(out.rows[0].new_name, "a.txt");
        assert_eq!(
            out.renames(&items),
            vec![(items[0].path.clone(), "a.txt".to_owned())]
        );
    }

    #[test]
    fn name_rules_win_over_conflicts() {
        // Invalid beats duplicate: both rows get the same broken name.
        let items = [file(1, "dir", "a.txt"), file(2, "dir", "b.txt")];
        let rule = RenameRule::Numbering(NumberingConfig {
            prefix: "bad?".to_owned(),
            suffix: String::new(),
            number: NumberSpec::default(),
        });
        let out = preview(
            &items,
            &rule,
            &Edits::new(),
            &siblings("dir", &["a.txt", "b.txt"]),
            &EvalContext::default(),
        );
        assert!(
            out.rows
                .iter()
                .all(|r| r.status == RowStatus::InvalidName(NameError::BadChars)),
            "{:?}",
            out.rows
        );
        // Duplicate beats existing: both rows aim at a name a bystander has.
        let mut edits = Edits::new();
        edits.insert(1, "same.txt".to_owned());
        edits.insert(2, "same.txt".to_owned());
        let out = preview(
            &items,
            &RenameRule::Manual,
            &edits,
            &siblings("dir", &["a.txt", "b.txt", "same.txt"]),
            &EvalContext::default(),
        );
        assert!(
            out.rows
                .iter()
                .all(|r| r.status == RowStatus::ConflictDuplicateBatch),
            "{:?}",
            out.rows
        );
        // An empty name is invalid.
        let mut edits = Edits::new();
        edits.insert(1, String::new());
        let out = preview(
            &items,
            &RenameRule::Manual,
            &edits,
            &siblings("dir", &["a.txt"]),
            &EvalContext::default(),
        );
        assert_eq!(out.rows[0].status, RowStatus::InvalidName(NameError::Empty));
        assert_eq!(out.rows[1].status, RowStatus::Unchanged);
    }

    #[test]
    fn folders_conflict_only_inside_their_own_folder() {
        // The same target name is free because the rows live in different folders.
        let items = [file(1, "left", "a.txt"), file(2, "right", "b.txt")];
        let mut edits = Edits::new();
        edits.insert(1, "same.txt".to_owned());
        edits.insert(2, "same.txt".to_owned());
        let mut sibs = Siblings::new();
        sibs.add_folder(Path::new("left"), ["a.txt".to_owned()]);
        sibs.add_folder(Path::new("right"), ["b.txt".to_owned()]);
        let out = preview(
            &items,
            &RenameRule::Manual,
            &edits,
            &sibs,
            &EvalContext::default(),
        );
        assert!(out.rows.iter().all(|r| r.status == RowStatus::Changed));
    }

    #[test]
    fn folder_paths_compare_case_insensitively() {
        // The same folder spelled two ways is still one folder for duplicates...
        let items = [file(1, "Left", "a.txt"), file(2, "LEFT", "b.txt")];
        let mut edits = Edits::new();
        edits.insert(1, "same.txt".to_owned());
        edits.insert(2, "same.txt".to_owned());
        let out = preview(
            &items,
            &RenameRule::Manual,
            &edits,
            &Siblings::new(),
            &EvalContext::default(),
        );
        assert!(
            out.rows
                .iter()
                .all(|r| r.status == RowStatus::ConflictDuplicateBatch),
            "{:?}",
            out.rows
        );
        // ...and its listed names are found whatever the spelling of the path.
        let mut edits = Edits::new();
        edits.insert(1, "taken.txt".to_owned());
        let out = preview(
            &items[..1],
            &RenameRule::Manual,
            &edits,
            &siblings("left", &["a.txt", "taken.txt"]),
            &EvalContext::default(),
        );
        assert_eq!(out.rows[0].status, RowStatus::ConflictExisting);
    }

    #[test]
    fn plan_for_a_swap_stages_both_sources() {
        let sibs = siblings("dir", &["a.txt", "b.txt"]);
        let changes = vec![
            (PathBuf::from("dir/a.txt"), "b.txt".to_owned()),
            (PathBuf::from("dir/b.txt"), "a.txt".to_owned()),
        ];
        let phases = plan_with_pid(&changes, &sibs, 42);
        assert_eq!(phases.len(), 2);
        let staged = &phases[0];
        assert_eq!(staged.len(), 2);
        assert!(staged.iter().all(|step| step.staged));
        let finals = &phases[1];
        assert_eq!(finals.len(), 2);
        assert!(finals.iter().all(|step| !step.staged));
        // The final steps start from the temporary names, so neither name is taken twice.
        assert_eq!(finals[0].from, staged[0].target());
        assert_eq!(finals[1].from, staged[1].target());
        assert_eq!(finals[0].target(), Path::new("dir").join("b.txt"));
        assert_eq!(finals[1].target(), Path::new("dir").join("a.txt"));
    }

    #[test]
    fn plan_for_a_chain_stages_only_the_claimed_source() {
        let sibs = siblings("dir", &["1.txt", "2.txt"]);
        let changes = vec![
            (PathBuf::from("dir/1.txt"), "2.txt".to_owned()),
            (PathBuf::from("dir/2.txt"), "3.txt".to_owned()),
        ];
        let phases = plan_with_pid(&changes, &sibs, 42);
        assert_eq!(phases.len(), 2);
        assert_eq!(phases[0].len(), 1);
        assert_eq!(phases[0][0].from, PathBuf::from("dir/2.txt"));
        assert!(phases[0][0].staged);
        assert_eq!(phases[1].len(), 2);
        // The chain runs from the end: 2 is free once it has moved to 3.
        assert_eq!(phases[1][0].from, PathBuf::from("dir/1.txt"));
        assert_eq!(
            phases[1][1].from,
            Path::new("dir").join(&phases[0][0].to_name)
        );
    }

    #[test]
    fn plan_for_a_case_only_change_has_one_phase() {
        let sibs = siblings("dir", &["A.txt"]);
        let changes = vec![(PathBuf::from("dir/A.txt"), "a.txt".to_owned())];
        let phases = plan_with_pid(&changes, &sibs, 42);
        assert_eq!(phases.len(), 1);
        assert_eq!(phases[0].len(), 1);
        assert!(!phases[0][0].staged);
        assert_eq!(phases[0][0].target(), Path::new("dir").join("a.txt"));
    }

    #[test]
    fn plan_for_a_free_target_does_not_stage() {
        let sibs = siblings("dir", &["a.txt"]);
        let changes = vec![(PathBuf::from("dir/a.txt"), "b.txt".to_owned())];
        let phases = plan_with_pid(&changes, &sibs, 42);
        assert_eq!(phases.len(), 1);
        assert_eq!(phases[0][0].from, PathBuf::from("dir/a.txt"));
    }

    #[test]
    fn plan_renames_children_before_their_folder() {
        let sibs = siblings("dir", &["sub"]);
        let changes = vec![
            (PathBuf::from("dir/sub"), "renamed".to_owned()),
            (PathBuf::from("dir/sub/a.txt"), "b.txt".to_owned()),
        ];
        let phases = plan_with_pid(&changes, &sibs, 42);
        // Nothing has to move away, so only the final phases are split, deepest first.
        assert_eq!(phases.len(), 2);
        assert_eq!(
            phases[0][0].from,
            PathBuf::from("dir/sub/a.txt"),
            "{phases:?}"
        );
        assert_eq!(phases[1][0].from, PathBuf::from("dir/sub"));
    }

    #[test]
    fn temp_names_avoid_siblings_targets_and_each_other() {
        // The first temporary name is taken by an existing entry already.
        let sibs = siblings("dir", &["a.txt", "b.txt", "__arke_rename_42_0__"]);
        let changes = vec![
            (PathBuf::from("dir/a.txt"), "b.txt".to_owned()),
            (PathBuf::from("dir/b.txt"), "a.txt".to_owned()),
        ];
        let phases = plan_with_pid(&changes, &sibs, 42);
        let staged = &phases[0];
        assert_eq!(staged[0].to_name, "__arke_rename_42_0__ (2)");
        assert_eq!(staged[1].to_name, "__arke_rename_42_1__");
        assert_ne!(staged[0].to_name, staged[1].to_name);
        // The temporary names are usable file names and nobody else's final name.
        for step in staged {
            assert!(path::validate_file_name(&step.to_name).is_ok());
            assert_ne!(step.to_name, "a.txt");
            assert_ne!(step.to_name, "b.txt");
        }
        // Nothing is left behind once the final phase has run.
        let finals = &phases[1];
        let end: Vec<PathBuf> = finals.iter().map(RenameStep::target).collect();
        let mut sorted = end.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), end.len());
        assert_eq!(
            sorted,
            vec![
                Path::new("dir").join("a.txt"),
                Path::new("dir").join("b.txt")
            ]
        );
    }

    #[test]
    fn plan_without_changes_has_no_phases() {
        assert!(plan_with_pid(&[], &Siblings::new(), 42).is_empty());
    }
}
