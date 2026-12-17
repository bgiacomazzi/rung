//! Zip archives: looking inside one and opening what it holds.
//!
//! An archive is known by its first bytes, whatever it is called. It is
//! expanded in memory through `rung_safe::zip`, with every cap of that
//! reader in force, and then identified by what it holds: a TwinCAT project
//! folder, a folder of Siemens exports or a version control workspace,
//! Rockwell `.L5X` and `.ACD` files, PLCopen XML. One project is opened as
//! if it had been given directly. Several are listed for the caller to
//! choose from. A vendor project that Rung does not read yet is named.
//!
//! An archive inside the archive is looked into as well, one level and no
//! further, against the same caps. Its files appear under its own name, as
//! if it were a folder.
//!
//! A CODESYS project file inside the archive is a zip too. It is not
//! looked into as an inner archive: it is one project, listed under its
//! own name and read by its reader with what is left of the caller's
//! allowance. A project archive inside the archive would be a second level
//! down, and is named and not read.

use crate::folder::{codesys_head, CodesysHead};
use crate::native;
use crate::{admitted, folder, read_source, readers, ReadError, ReadOptions, Reader, Source};
use rung_model::Project;
use rung_safe::fs::{extension, parent};
use rung_safe::zip::{self, Archive, Files, ZipLimits};
use std::collections::{BTreeSet, HashMap};

/// The name archives go by in errors.
pub const NAME: &str = "Zip archive";

/// Most things listed from one archive.
pub const MAX_LISTED: usize = 500;

/// How much of a file a reader looks at to recognise it.
const HEAD: usize = 4096;

/// A member this small may be read to learn a version.
const SMALL_MEMBER: u64 = 1024 * 1024;

/// One thing found inside an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inside {
    /// Where it is inside the archive, with `/` separators: a file, or a
    /// folder. Empty when it is the whole archive.
    pub path: String,
    /// The format's name.
    pub format: String,
    /// False for a vendor project Rung does not read yet, and for an inner
    /// archive that was refused.
    pub readable: bool,
    /// Why it cannot be opened, when it cannot.
    pub note: Option<String>,
}

/// What opening a path gave.
#[derive(Debug, Clone, PartialEq)]
pub enum Opened {
    /// One project.
    Project(Box<Project>),
    /// An archive that holds several. Open one with [`open_inside`], or
    /// with the path of the archive followed by [`Inside::path`].
    Several(Contents),
}

/// The projects an archive holds.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Contents {
    /// What was found, sorted by path.
    pub items: Vec<Inside>,
    /// How many more were found than are listed.
    pub more: usize,
}

impl Contents {
    /// The error for a caller that needed one project.
    pub fn error(&self) -> ReadError {
        let mut names: Vec<&str> = self
            .items
            .iter()
            .take(8)
            .map(|item| item.path.as_str())
            .collect();
        let total = self.items.len() + self.more;
        if total > names.len() {
            names.push("...");
        }
        ReadError::unsupported(
            NAME,
            format!(
                "it holds {total} controller programs, and this needs one. Open one of them: {}",
                names.join(", ")
            ),
        )
    }
}

fn limits(options: &ReadOptions) -> ZipLimits {
    ZipLimits {
        max_entries: options.max_files,
        max_entry_bytes: options.max_file_bytes,
        max_total_bytes: options.max_expanded_bytes,
        ..ZipLimits::default()
    }
}

fn refused(error: zip::ZipError) -> ReadError {
    ReadError::refused(NAME, error.to_string())
}

fn base(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// True when `name` is `folder` itself or lies below it.
fn is_under(name: &str, folder: &str) -> bool {
    folder.is_empty()
        || name
            .strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The deepest folder that holds every one of `names`.
fn common_folder<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    let mut common: Option<&str> = None;
    for name in names {
        let mut folder = parent(name);
        if let Some(current) = common {
            while !is_under(current, folder) {
                folder = parent(folder);
            }
        }
        common = Some(folder);
    }
    common.unwrap_or("").to_string()
}

/// Everything an archive holds, expanded, with what could not be.
struct Expanded {
    /// Files of the archive and, under its name, of each archive inside it.
    files: Files,
    /// The data file of each TIA Portal project in the archive, by the
    /// project's folder. Nothing else of such a project is expanded.
    tia: Vec<(String, Vec<u8>)>,
    /// TIA Portal projects whose data file is in the archive and could not
    /// be expanded, by the project's folder, with why.
    tia_refused: Vec<(String, String)>,
    /// Vendor projects found by name; their files are not in `files`. One
    /// that is not in `tia` is named but not read.
    natives: Vec<native::Held>,
    /// Inner archives that were refused, with the reason.
    refused: Vec<(String, String)>,
    /// CODESYS project files among `files`, each with why it cannot be
    /// read when it cannot.
    codesys: Vec<(String, Option<ReadError>)>,
    /// What is left of the caller's allowance of expanded bytes.
    left: u64,
}

/// Where the data file of the TIA Portal project in `folder` is, in lower case.
fn tia_data_file(folder: &str) -> String {
    if folder.is_empty() {
        "system/pedata.plf".to_string()
    } else {
        format!("{}/system/pedata.plf", folder.to_lowercase())
    }
}

/// Entry names in lower case, each with its place in the archive.
fn by_lower_name(names: &[String]) -> HashMap<String, usize> {
    let mut places = HashMap::new();
    for (index, name) in names.iter().enumerate() {
        places.entry(name.to_lowercase()).or_insert(index);
    }
    places
}

/// The folders whose files are not expanded: a vendor project's own data
/// is not read file by file, and a large one must not use up the allowance
/// of what can be read. A TIA Portal project file with no data file under
/// it marks nothing: a stray name must not hide what lies beside it.
fn claimed(natives: &[native::Held], has_file: impl Fn(&str) -> bool) -> Vec<&str> {
    natives
        .iter()
        .filter(|held| !held.native.is_tia() || has_file(&tia_data_file(&held.folder)))
        .map(|held| held.folder.as_str())
        .collect()
}

/// An archive too large to expand, when it holds a vendor project: only
/// the directory is checked, and of the content only the data file of a
/// TIA Portal project is expanded, under the caller's limits: its size,
/// what is left of the allowance, and the compression ratio the archive as
/// a whole was held to. Whatever else the archive holds is not looked at.
fn too_large_to_expand(
    name: &str,
    bytes: &[u8],
    options: &ReadOptions,
    error: zip::ZipError,
) -> Result<Expanded, ReadError> {
    let caps = limits(options);
    let names_only = ZipLimits {
        max_entry_bytes: u64::MAX,
        max_total_bytes: u64::MAX,
        max_ratio: u64::MAX,
        ..caps
    };
    let Ok(mut archive) = Archive::open(bytes, &names_only) else {
        return Err(refused(error));
    };
    let names: Vec<String> = (0..archive.len())
        .filter_map(|index| archive.name(index).map(str::to_string))
        .collect();
    let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let natives = native::held(&name_refs, |_| None);
    let Some(first) = natives.first() else {
        return Err(refused(error));
    };
    let shown = |folder: &str| -> String {
        (if folder.is_empty() {
            name
        } else {
            base(folder)
        })
        .chars()
        .take(80)
        .collect()
    };

    let places = by_lower_name(&names);
    let mut left = options.max_expanded_bytes;
    let mut tia: Vec<(String, Vec<u8>)> = Vec::new();
    for held in natives.iter().filter(|held| held.native.is_tia()) {
        let Some(&index) = places.get(&tia_data_file(&held.folder)) else {
            continue;
        };
        let size = archive.size(index).unwrap_or(u64::MAX);
        let limit = options.max_file_bytes.min(left);
        if size > limit {
            return Err(ReadError::TooLarge {
                message: format!(
                    "{} is a {} project, and its data file is larger than {limit} bytes",
                    shown(&held.folder),
                    held.native.product
                ),
            });
        }
        archive.check_ratio(index, &caps).map_err(refused)?;
        tia.push((held.folder.clone(), archive.read(index).map_err(refused)?));
        left -= size;
    }
    if tia.is_empty() {
        return Err(first.native.error(&shown(&first.folder)));
    }
    Ok(Expanded {
        files: Vec::new(),
        tia,
        tia_refused: Vec::new(),
        natives,
        refused: Vec::new(),
        codesys: Vec::new(),
        left,
    })
}

fn expand(name: &str, bytes: &[u8], options: &ReadOptions) -> Result<Expanded, ReadError> {
    let mut archive = match Archive::open(bytes, &limits(options)) {
        Ok(archive) => archive,
        // A vendor project is often larger than the caps. It is not going
        // to be expanded whole, so it can still be named, or read from the
        // one file that matters.
        Err(
            error @ (zip::ZipError::EntryTooLarge { .. }
            | zip::ZipError::TotalTooLarge { .. }
            | zip::ZipError::Ratio { .. }),
        ) => return too_large_to_expand(name, bytes, options, error),
        Err(other) => return Err(refused(other)),
    };
    let names: Vec<String> = (0..archive.len())
        .filter_map(|index| archive.name(index).map(str::to_string))
        .collect();
    let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let places = by_lower_name(&names);
    let mut small = |wanted: &str| {
        let index = names.iter().position(|name| name == wanted)?;
        archive.size(index).filter(|size| *size <= SMALL_MEMBER)?;
        archive.read(index).ok()
    };
    let mut natives = native::held(&name_refs, &mut small);
    let mut tia: Vec<(String, Vec<u8>)> = Vec::new();
    let mut tia_refused: Vec<(String, String)> = Vec::new();
    for held in natives.iter().filter(|held| held.native.is_tia()) {
        if let Some(&index) = places.get(&tia_data_file(&held.folder)) {
            // A data file that is damaged, or past the allowance, is not
            // expanded; the project is then listed with that reason.
            match archive.read(index) {
                Ok(data) => tia.push((held.folder.clone(), data)),
                Err(error) => tia_refused.push((held.folder.clone(), error.to_string())),
            }
        }
    }

    let mut files: Files = Vec::new();
    let skipped = claimed(&natives, |data_file| places.contains_key(data_file));
    for (index, name) in names.iter().enumerate() {
        if skipped.iter().any(|folder| is_under(name, folder)) {
            continue;
        }
        files.push((name.clone(), archive.read(index).map_err(refused)?));
    }

    // CODESYS project files: each is one project, whatever container it is in.
    let mut codesys: Vec<(String, Option<ReadError>)> = Vec::new();
    for (name, content) in &files {
        let own = base(name);
        match codesys_head(own, &content[..content.len().min(HEAD)], options) {
            Some(CodesysHead::Closed(error)) => codesys.push((name.clone(), Some(error))),
            Some(CodesysHead::Zip) => {
                let within = ReadOptions {
                    max_expanded_bytes: archive.remaining_bytes(),
                    ..options.clone()
                };
                if rung_codesys::archived_project_name(content, &within).is_some() {
                    // A project archive in an archive: its project is two levels down.
                    codesys.push((name.clone(), Some(native::codesys_inside().error(own))));
                } else if let Some(answer) = rung_codesys::check(own, content, &within) {
                    codesys.push((name.clone(), answer.err()));
                }
            }
            None => {}
        }
    }
    let is_codesys = |name: &str| codesys.iter().any(|(found, _)| found == name);

    // One level down, and only here: what an inner archive holds is never
    // opened as an archive again.
    let taken: BTreeSet<String> = names.iter().map(|name| name.to_lowercase()).collect();
    let mut refused_inner = Vec::new();
    let mut inner_files: Files = Vec::new();
    for (name, content) in files
        .iter()
        .filter(|(name, content)| zip::is_zip(content) && !is_codesys(name))
    {
        // The inner archive's files go under its name; a folder of that name must not exist.
        let prefix = format!("{}/", name.to_lowercase());
        if taken
            .range(prefix.clone()..)
            .next()
            .is_some_and(|other| other.starts_with(&prefix))
        {
            refused_inner.push((
                name.clone(),
                "a folder beside it has the same name".to_string(),
            ));
            continue;
        }
        match archive.read_nested(content) {
            Ok(inner) => {
                let inner_names: Vec<&str> = inner
                    .iter()
                    .map(|(inner_name, _)| inner_name.as_str())
                    .collect();
                let lookup = |wanted: &str| {
                    inner
                        .iter()
                        .find(|(n, c)| n == wanted && c.len() as u64 <= SMALL_MEMBER)
                        .map(|(_, c)| c.clone())
                };
                let held = native::held(&inner_names, lookup);
                let inner_places = by_lower_name(
                    &inner
                        .iter()
                        .map(|(inner_name, _)| inner_name.clone())
                        .collect::<Vec<_>>(),
                );
                for project in held.iter().filter(|held| held.native.is_tia()) {
                    if let Some((_, data)) = inner_places
                        .get(&tia_data_file(&project.folder))
                        .map(|index| &inner[*index])
                    {
                        let folder = if project.folder.is_empty() {
                            name.clone()
                        } else {
                            format!("{name}/{}", project.folder)
                        };
                        tia.push((folder, data.clone()));
                    }
                }
                let skipped = claimed(&held, |data_file| inner_places.contains_key(data_file));
                for (inner_name, inner_content) in &inner {
                    if !skipped.iter().any(|folder| is_under(inner_name, folder)) {
                        inner_files.push((format!("{name}/{inner_name}"), inner_content.clone()));
                    }
                }
                natives.extend(held.into_iter().map(|held| native::Held {
                    folder: if held.folder.is_empty() {
                        name.clone()
                    } else {
                        format!("{name}/{}", held.folder)
                    },
                    native: held.native,
                }));
            }
            Err(error) => refused_inner.push((name.clone(), error.to_string())),
        }
    }
    files.extend(inner_files);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let left = archive.remaining_bytes();
    Ok(Expanded {
        files,
        tia,
        tia_refused,
        natives,
        refused: refused_inner,
        codesys,
        left,
    })
}

/// What the expanded archive holds, sorted by path.
fn contents(expanded: &Expanded) -> Vec<Inside> {
    let all = readers();
    let mut items: Vec<Inside> = Vec::new();
    let mut add = |path: String, format: &str| {
        if !items
            .iter()
            .any(|item| item.path == path && item.format == format)
        {
            items.push(Inside {
                path,
                format: format.to_string(),
                readable: true,
                note: None,
            });
        }
    };

    // What each file is, going by its first bytes. An inner archive is
    // itself nothing: what it holds is listed under its name.
    let recognised: Vec<(&str, &dyn Reader)> = expanded
        .files
        .iter()
        .filter(|(name, content)| {
            !zip::is_zip(content) && !expanded.codesys.iter().any(|(found, _)| found == name)
        })
        .filter_map(|(name, content)| {
            let head = &content[..content.len().min(HEAD)];
            folder::recognise(&all, base(name), head).map(|reader| (name.as_str(), reader))
        })
        .collect();

    // TwinCAT: one project per PLC project file. When a TwinCAT project
    // file sits above exactly one of them, the project starts there.
    let twincat: Vec<&str> = recognised
        .iter()
        .filter(|(_, reader)| reader.id() == rung_twincat::ID)
        .map(|(name, _)| *name)
        .collect();
    let plc_folders: Vec<&str> = twincat
        .iter()
        .filter(|name| extension(name) == "plcproj")
        .map(|name| parent(name))
        .collect();
    let system_folders: Vec<&str> = twincat
        .iter()
        .filter(|name| extension(name) == "tsproj")
        .map(|name| parent(name))
        .collect();
    let above_one: Vec<&str> = system_folders
        .iter()
        .filter(|system| {
            plc_folders
                .iter()
                .filter(|plc| is_under(plc, system))
                .count()
                == 1
        })
        .copied()
        .collect();
    let mut roots: Vec<&str> = Vec::new();
    for plc in &plc_folders {
        let above = above_one.iter().find(|system| is_under(plc, system));
        roots.push(above.copied().unwrap_or(*plc));
    }
    let loose: Vec<&str> = twincat
        .iter()
        .filter(|name| !matches!(extension(name).as_str(), "plcproj" | "tsproj"))
        .filter(|name| !roots.iter().any(|root| is_under(name, root)))
        .copied()
        .collect();
    for root in &roots {
        add(root.to_string(), rung_twincat::NAME);
    }
    match loose.as_slice() {
        [] => {}
        [only] => add(only.to_string(), rung_twincat::NAME),
        several => add(common_folder(several.iter().copied()), rung_twincat::NAME),
    }

    // Siemens: every export and source file in the archive is one project,
    // the way a folder of them is.
    let siemens_name = all
        .iter()
        .find(|reader| reader.id() == "siemens")
        .map_or("Siemens", |reader| reader.name());
    let workspace = |name: &str| {
        name == ".vci/workspace.vci.config" || name.ends_with("/.vci/workspace.vci.config")
    };
    let markers: Vec<&str> = expanded
        .files
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|name| workspace(name))
        .collect();
    let siemens: Vec<&str> = recognised
        .iter()
        .filter(|(_, reader)| reader.id() == "siemens")
        .map(|(name, _)| *name)
        .collect();
    match (siemens.as_slice(), markers.is_empty()) {
        ([], _) => {}
        ([only], true) => add(only.to_string(), siemens_name),
        // The marker is two levels below the folder it marks.
        _ => add(
            common_folder(
                siemens
                    .iter()
                    .copied()
                    .chain(markers.iter().map(|marker| parent(marker))),
            ),
            siemens_name,
        ),
    }

    // Everything else is one file, one project.
    for (name, reader) in &recognised {
        if reader.id() != rung_twincat::ID && reader.id() != "siemens" {
            add(name.to_string(), reader.name());
        }
    }

    for held in &expanded.natives {
        // A TIA Portal project whose data file is in the archive is read.
        if expanded
            .tia
            .iter()
            .any(|(folder, _)| *folder == held.folder)
        {
            items.push(Inside {
                path: held.folder.clone(),
                format: rung_tia::NAME.to_string(),
                readable: true,
                note: None,
            });
            continue;
        }
        // One whose data file is there and could not be expanded says why.
        if let Some((_, reason)) = expanded
            .tia_refused
            .iter()
            .find(|(folder, _)| *folder == held.folder)
        {
            items.push(Inside {
                path: held.folder.clone(),
                format: rung_tia::NAME.to_string(),
                readable: false,
                note: Some(reason.clone()),
            });
            continue;
        }
        items.push(Inside {
            path: held.folder.clone(),
            format: held.native.label(),
            readable: false,
            note: Some(held.native.error(base(&held.folder)).to_string()),
        });
    }
    for (name, error) in &expanded.codesys {
        items.push(Inside {
            path: name.clone(),
            format: rung_codesys::NAME.to_string(),
            readable: error.is_none(),
            note: error.as_ref().map(ReadError::to_string),
        });
    }
    for (name, reason) in &expanded.refused {
        items.push(Inside {
            path: name.clone(),
            format: NAME.to_string(),
            readable: false,
            note: Some(reason.clone()),
        });
    }
    items.sort_by(|a, b| a.path.cmp(&b.path));
    items
}

/// Reads the file or folder at `path` inside the expanded archive.
fn read_inside(
    expanded: Expanded,
    archive_name: &str,
    path: &str,
    options: &ReadOptions,
) -> Result<Project, ReadError> {
    let stem = archive_name
        .rsplit_once('.')
        .map_or(archive_name, |(stem, _)| stem);
    let path = path.trim_matches('/');
    let path = if path == "." { "" } else { path };
    if let Some((folder, data)) = expanded.tia.iter().find(|(folder, _)| folder == path) {
        let mut project = admitted(rung_tia::read_data_with(data, options)?.0, rung_tia::NAME)?;
        project.source.file_name = Some(if folder.is_empty() {
            archive_name.to_string()
        } else {
            base(folder).to_string()
        });
        return Ok(project);
    }
    if let Some((_, reason)) = expanded
        .tia_refused
        .iter()
        .find(|(folder, _)| folder == path)
    {
        return Err(ReadError::refused(NAME, reason.clone()));
    }
    if let Some(held) = expanded.natives.iter().find(|held| held.folder == path) {
        let name = if path.is_empty() {
            archive_name
        } else {
            base(path)
        };
        return Err(held.native.error(name));
    }
    if let Some((_, reason)) = expanded.refused.iter().find(|(name, _)| name == path) {
        return Err(ReadError::refused(NAME, reason.clone()));
    }
    if let Some((name, error)) = expanded.codesys.iter().find(|(name, _)| name == path) {
        if let Some(error) = error {
            return Err(error.clone());
        }
        let content = expanded
            .files
            .iter()
            .find(|(found, _)| found == name)
            .map(|(_, content)| content.as_slice());
        // What the archive around it expanded has come off the allowance.
        let within = ReadOptions {
            max_expanded_bytes: expanded.left,
            ..options.clone()
        };
        return admitted(
            rung_codesys::read_bytes(base(name), content.unwrap_or_default(), &within)?,
            rung_codesys::NAME,
        );
    }
    let file = expanded
        .files
        .iter()
        .find(|(name, content)| name == path && !zip::is_zip(content));
    if let Some((name, content)) = file {
        return read_source(
            &Source::File {
                name: base(name),
                bytes: content,
            },
            options,
        );
    }
    let below: Files = expanded
        .files
        .into_iter()
        .filter(|(name, _)| name != path && is_under(name, path))
        .map(|(name, content)| {
            (
                name[path.len()..].trim_start_matches('/').to_string(),
                content,
            )
        })
        .collect();
    if below.is_empty() {
        let shown: String = path.chars().take(80).collect();
        return Err(ReadError::unsupported(
            NAME,
            format!("it holds nothing at {shown}"),
        ));
    }
    let name = if path.is_empty() { stem } else { base(path) };
    read_source(
        &Source::Files {
            name,
            files: &below,
        },
        options,
    )
}

/// Opens the archive in `bytes`. With `inside`, opens the file or folder
/// at that path in it; without, opens the one project it holds or lists
/// the several.
pub fn open_bytes(
    name: &str,
    bytes: &[u8],
    inside: Option<&str>,
    options: &ReadOptions,
) -> Result<Opened, ReadError> {
    let expanded = expand(name, bytes, options)?;
    let finish = |result: Result<Project, ReadError>| {
        result.map(|mut project| {
            project.source.file_name = Some(name.to_string());
            Opened::Project(Box::new(project))
        })
    };
    if let Some(path) = inside {
        return finish(read_inside(expanded, name, path, options));
    }
    let mut items = contents(&expanded);
    match items.as_slice() {
        [] => Err(ReadError::unsupported(
            NAME,
            "it holds no controller program that this build of Rung reads",
        )),
        [only] => {
            let path = only.path.clone();
            finish(read_inside(expanded, name, &path, options))
        }
        _ => {
            let more = items.len().saturating_sub(MAX_LISTED);
            items.truncate(MAX_LISTED);
            Ok(Opened::Several(Contents { items, more }))
        }
    }
}

/// Opens the file or folder at `inside` in the archive in `bytes`: the
/// call for a chooser, after [`Opened::Several`].
pub fn open_inside(
    name: &str,
    bytes: &[u8],
    inside: &str,
    options: &ReadOptions,
) -> Result<Project, ReadError> {
    match open_bytes(name, bytes, Some(inside), options)? {
        Opened::Project(project) => Ok(*project),
        Opened::Several(contents) => Err(contents.error()),
    }
}
