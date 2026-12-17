//! Answering a name typed by a person: every tag it can mean, and the
//! block or list it may be the name of.

use crate::flow::MAX_LISTED;
use crate::index::{Index, Owner};
use crate::types::{Asked, Container, Match, Member, ScopeCount};
use crate::{MAX_MEMBERS, MAX_SCOPES};

impl Index {
    /// Everything a typed name can mean.
    ///
    /// * A bare name (`Start`) that several scopes declare gives each
    ///   scope's tag with its own uses, controller scope first.
    /// * `Program.Tag` (`MAIN.bMotor`, `FC_Stl.Motor`, `GVL_Plant.bEstopOk`,
    ///   and `\Program.Tag` in Logix) gives the tag of that scope.
    /// * A member or bit (`Timer1.DN`, `MAIN.fbTimer.Q`) gives the tag with
    ///   the uses of that member.
    /// * The name of a program, block, data block, global variable list or
    ///   Add-On Instruction gives [`Asked::container`].
    ///
    /// The answer is bounded however many scopes share the name: the first
    /// [`MAX_SCOPES`] in full, then [`MAX_LISTED`] by scope and number of
    /// uses, the rest counted.
    pub fn ask(&self, tag: &str) -> Asked<'_> {
        self.answer(self.resolve(tag, None), tag)
    }

    /// [`Index::ask`] for a name written inside `program`: what the name
    /// means there comes first and alone when that scope knows it.
    pub fn ask_in(&self, program: &str, tag: &str) -> Asked<'_> {
        let scoped = self.resolve(tag, Some(program));
        if scoped.is_empty() {
            return self.ask(tag);
        }
        self.answer(scoped, tag)
    }

    fn answer(&self, resolved: Vec<(usize, String)>, tag: &str) -> Asked<'_> {
        let scopes = resolved.len();
        let mut matches = Vec::new();
        let mut more_scopes = Vec::new();
        for (number, member) in resolved {
            let Some(entry) = self.entries.get(number) else {
                continue;
            };
            if matches.len() < MAX_SCOPES {
                matches.push(Match {
                    entry,
                    references: entry
                        .references
                        .iter()
                        .filter(|reference| reference.is_of_member(&member))
                        .collect(),
                    member,
                    writers: self.writers_of(number, usize::MAX),
                    drives: self.driven_by(number),
                });
            } else if more_scopes.len() < MAX_LISTED {
                let declaration = entry.declaration.as_ref();
                more_scopes.push(ScopeCount {
                    scope: declaration.map(|d| d.scope.clone()).unwrap_or_default(),
                    declared: declaration.is_some(),
                    uses: entry.references.len(),
                });
            } else {
                break;
            }
        }
        Asked {
            scopes_omitted: scopes.saturating_sub(matches.len() + more_scopes.len()),
            matches,
            scopes,
            more_scopes,
            container: self.container(tag),
        }
    }

    /// The program, block, data block, global variable list or Add-On
    /// Instruction of this name, with what it declares and how often each
    /// variable is used. Siemens quotes around the name are ignored.
    pub fn container(&self, name: &str) -> Option<Container> {
        let owner: &Owner = self.names.owner(name.trim().trim_matches('"'))?;
        // Entries are numbered in declaration order.
        let mut numbers: Vec<usize> = owner.tags.values().copied().collect();
        numbers.sort_unstable();
        let members: Vec<Member> = numbers
            .iter()
            .take(MAX_MEMBERS)
            .filter_map(|number| self.entries.get(*number))
            .map(|entry| Member {
                name: entry.name.clone(),
                data_type: entry
                    .declaration
                    .as_ref()
                    .map(|d| d.data_type.clone())
                    .unwrap_or_default(),
                uses: entry.references.len(),
                reads: entry.references.iter().filter(|r| r.reads()).count(),
                writes: entry.references.iter().filter(|r| r.writes()).count(),
            })
            .collect();
        Some(Container {
            name: owner.name.clone(),
            kind: owner.kind.clone(),
            qualified_only: owner.qualified_only,
            members_omitted: numbers.len().saturating_sub(members.len()),
            members,
        })
    }
}
