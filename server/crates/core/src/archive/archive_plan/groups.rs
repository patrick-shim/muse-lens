//! Steps in small groups that are applied in one transaction each.
use super::*;

pub(super) struct Draft<'a> {
    pub(super) step: Step,
    /// Where the plan sorts it.
    pub(super) path: &'a str,
    pub(super) place: Option<&'a KnownPlace>,
}
impl Draft<'_> {
    /// The path that this step newly registers, and whether only as conflicting.
    pub(super) fn registers(&self) -> Option<(&str, bool)> {
        match &self.step.action {
            Action::Add {
                path, conflicting, ..
            }
            | Action::Move {
                path, conflicting, ..
            }
            | Action::Edit {
                path, conflicting, ..
            } => Some((path, *conflicting)),
            Action::Confirm {
                collision_ended: true,
                ..
            } => Some((self.path, false)),
            _ => None,
        }
    }
    /// Steps that share one of these belong together.
    fn relations(&self) -> Vec<String> {
        let mut all = vec![format!("path {}", collision_key(self.path))];
        if let Some(place) = self.place {
            all.push(format!("path {}", collision_key(&place.path)));
            all.push(format!("photo {}", place.photo));
        }
        match &self.step.action {
            Action::Add {
                bytes: Bytes::Known(photo),
                ..
            } => all.push(format!("photo {photo}")),
            Action::Add {
                bytes: Bytes::New(new),
                ..
            }
            | Action::Edit { new, .. } => all.push(format!("bytes {}", new.sha256)),
            _ => {}
        }
        all
    }
}
/// Groups of at most [`SCANNER_GROUP`] steps. Related steps, such as exchanged names, stay
/// in one group even if that makes it larger. What ends a place shares no group with what has
/// nothing to do with it: a check that did not search everywhere leaves those groups out.
pub(super) fn groups(steps: Vec<Draft<'_>>) -> Vec<Vec<Step>> {
    fn root(parents: &mut [usize], mut at: usize) -> usize {
        while parents[at] != at {
            parents[at] = parents[parents[at]];
            at = parents[at];
        }
        at
    }
    let mut parents: Vec<_> = (0..steps.len()).collect();
    let mut seen = HashMap::new();
    for (at, draft) in steps.iter().enumerate() {
        for relation in draft.relations() {
            let other = *seen.entry(relation).or_insert(at);
            let (a, b) = (root(&mut parents, at), root(&mut parents, other));
            // The earliest step leads, so the order of the paths is kept.
            parents[a.max(b)] = a.min(b);
        }
    }
    let mut related: BTreeMap<usize, Vec<Step>> = BTreeMap::new();
    for (at, draft) in steps.into_iter().enumerate() {
        related
            .entry(root(&mut parents, at))
            .or_default()
            .push(draft.step);
    }
    let gone = |steps: &Vec<Step>| {
        steps
            .iter()
            .any(|step| matches!(step.action, Action::Gone { .. }))
    };
    let (ending, others): (Vec<_>, Vec<_>) = related.into_values().partition(gone);
    let mut groups = filled(others);
    groups.extend(filled(ending));
    groups
}
fn filled(related: Vec<Vec<Step>>) -> Vec<Vec<Step>> {
    let mut groups: Vec<Vec<Step>> = Vec::new();
    for steps in related {
        match groups.last_mut() {
            Some(group) if group.len() + steps.len() <= SCANNER_GROUP => group.extend(steps),
            _ => groups.push(steps),
        }
    }
    groups
}
