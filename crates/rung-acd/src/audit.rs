//! Checks of what was recovered against second records the same file holds.
//!
//! An ACD stores several things twice. This module counts where the two
//! records disagree. It changes nothing in the project that is returned; the
//! numbers are for anyone who wants to know how far to trust one file.

/// Two name lists compared.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NameCheck {
    /// Names in both records.
    pub both: usize,
    /// Names only the object tree (`Comps.Dat`) has.
    pub only_tree: usize,
    /// Names only the other record has.
    pub only_other: usize,
}

/// What the file's second records say about one read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Audit {
    /// Record count stated in the `Comps.Dat` header, and records walked.
    pub comps_stated: Option<u32>,
    pub comps_walked: usize,
    /// Record count stated in the `SbRegion.Dat` header, and records walked.
    pub regions_stated: Option<u32>,
    pub regions_walked: usize,
    /// `Rung NT` regions in the file, and how many the reader placed in a
    /// routine. A region that is not placed is a deleted rung or a missed one.
    pub rung_regions: usize,
    pub rung_regions_placed: usize,
    /// Regions whose text is stored encrypted, and how many of them sit in a
    /// routine the reader lists. The rest belong to source-protected logic
    /// whose routine has no object record in the clear.
    pub closed_regions: usize,
    pub closed_regions_placed: usize,
    /// Rung comments in `Comments.Dat` (readable ones), and how many the
    /// reader put on a rung. The rest belong to deleted rungs or were missed.
    pub rung_comments: usize,
    pub rung_comments_placed: usize,
    /// `XRefs.Dat` was read.
    pub xrefs_read: bool,
    /// Placed rungs with at least one reference in their text.
    pub xref_rungs: usize,
    /// Of those, rungs that name an object `XRefs.Dat` does not list for them.
    pub xref_rungs_differ: usize,
    /// Unplaced `Rung NT` regions that `XRefs.Dat` still lists as referencers.
    pub xref_unplaced_rungs: usize,
    /// `TagInfo.XML` was read.
    pub tag_info_read: bool,
    pub controller_tags: NameCheck,
    pub program_tags: NameCheck,
    /// User data types and Add-On Instructions against the types listed in
    /// `TagInfo.XML` (which also lists built-in types, so only `only_tree`
    /// counts against the reader).
    pub types: NameCheck,
    /// The `Region Map` object was read.
    pub region_map_read: bool,
    /// Ladder routines whose rung chain was compared with the region map.
    pub region_map_routines: usize,
    /// Routines where the two give a different number of rungs.
    pub region_map_count_differs: usize,
    /// Routines with the same number of rungs in a different order.
    pub region_map_order_differs: usize,
    /// Objects whose settings are stored encrypted (versions 21.03 to 24).
    pub encrypted_objects: usize,
    /// The object tree is in the record layout of versions up to 23.
    pub legacy_layout: bool,
    /// A few of the disagreements in words, for whoever is chasing them.
    pub examples: Vec<String>,
    /// Controller name in `QuickInfo.XML` equals the controller object's name.
    pub controller_name_agrees: Option<bool>,
}

impl Audit {
    /// Most examples kept.
    pub(crate) const MAX_EXAMPLES: usize = 16;

    pub(crate) fn example(&mut self, text: String) {
        if self.examples.len() < Self::MAX_EXAMPLES {
            self.examples.push(text);
        }
    }
}
