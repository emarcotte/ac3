use std::{
    collections::{HashMap, VecDeque},
    fmt::{Debug, Display},
    hash::Hash,
};

use crate::variable_provider::{Variable, VariableID, VariableProvider};

pub trait DomainType: Clone + PartialEq + Copy + Debug + Display {}
pub trait IdentifierType: Eq + PartialEq + Hash + Ord + Copy + Clone + Display + Debug {}

pub type Trail<D> = Vec<(VariableID, D)>;

/// Iterate `x`'s remaining domain values, and keep any that satisfy available constraints.
fn retain<D, K>(
    x: &mut Variable<D, K>,
    y: &Variable<D, K>,
    constraints: &(impl ConstraintProvider<D, K> + ?Sized),
    trail: &mut Trail<D>,
) -> bool
where
    D: DomainType,
    K: IdentifierType,
{
    let mut revised = false;

    x.retain_checked(|x_ref, x_value| {
        let satisfies = y
            .possible_values()
            .iter()
            .any(|y_value| constraints.check(x_ref, x_value, y, y_value));
        if !satisfies {
            revised = true;
            trail.push((x_ref.index, *x_value));
        }
        satisfies
    });

    revised
}

/// Allows users to provide a mechanism to validate binary constraints between
/// two variables and their value.
pub trait ConstraintProvider<D, K>
where
    D: DomainType,
    K: Eq + PartialEq + Hash + Ord + Copy + Clone,
{
    /// Determine if variable a has a valid relationship with b based on their
    /// identity and value.
    fn check(&self, a: &Variable<D, K>, a_value: &D, b: &Variable<D, K>, b_value: &D) -> bool;
}

/// Utility type for making boxes a little simpler. Probably should be removed
/// from public API as it is only really needed for the [`HashMap`] implementation
/// of [`ConstraintProvider`].
pub type Constraint<D> = Box<dyn Fn(&D, &D) -> bool>;

/// Utility function for making [`Constraint`]s.
pub fn new_constraint<D>(f: impl Fn(&D, &D) -> bool + 'static) -> Constraint<D>
where
    D: DomainType,
{
    Box::new(f)
}

/// Removes invalid domain values from a given variable `x`, by verifying
/// constraints in relation to `y`.
fn revise<K, D>(
    variables: &mut VariableProvider<D, K>,
    constraints: &(impl ConstraintProvider<D, K> + ?Sized),
    x: VariableID,
    y: VariableID,
    trail: &mut Trail<D>,
) -> bool
where
    D: DomainType,
    K: IdentifierType,
{
    let mut revised = false;

    if let Some((x_var, y_var)) = variables.get_pair_mut(x, y)
        && retain(x_var, y_var, constraints, trail)
    {
        revised = true;
    }

    revised
}

/// Entrypoint for a very basic version of [AC-3](https://en.wikipedia.org/wiki/AC-3_algorithm).
///
/// Callers must provide:
///
/// - a [`VariableProvider`] that will be mutated, reducing the possible values for each variable.
/// - a [`ConstraintProvider`] that provides the rules for validating the relationships between variables
/// - a collection of pairs of variables that are used to indicate which variables are related to each other.
///
/// # Example
///
/// See `test::validate_ac3`.
pub fn ac3<K, D>(
    variables: &mut VariableProvider<D, K>,
    arcs: &[Arc],
    constraints: &(impl ConstraintProvider<D, K> + ?Sized),
    trail: &mut Trail<D>,
) where
    D: DomainType,
    K: IdentifierType,
{
    ArcGraph::new(arcs).propagate(variables, None, constraints, trail);
}

pub type Arc = (VariableID, VariableID);

#[derive(Clone, Copy, PartialEq, Hash, Eq, Debug)]
pub(crate) struct ArcID(usize);

pub(crate) struct ArcGraph {
    incoming: Vec<Vec<ArcID>>,
    all_arcs: Vec<Arc>,
    queued_arcs: Vec<bool>,
    queue: VecDeque<ArcID>,
}

impl ArcGraph {
    pub(crate) fn new(arcs: &[Arc]) -> Self {
        // Find the max VariableID index
        let num_vars = arcs
            .iter()
            .flat_map(|(a, b)| [a.index, b.index])
            .max()
            .map_or(0, |m| m + 1);

        let mut seen_arcs = HashMap::new();
        let mut all_arcs = Vec::new();

        // Group all incoming arcs `(neighbor, x)` by `x.0`
        let mut incoming = vec![Vec::new(); num_vars];
        for arc in arcs {
            let idx = ArcID(seen_arcs.len());
            if seen_arcs.insert(*arc, idx).is_none() {
                incoming[arc.1.index].push(idx);
                all_arcs.push(*arc);
            }
        }

        let queued_arcs = vec![false; seen_arcs.len()];

        let queue = VecDeque::with_capacity(all_arcs.len());

        Self {
            incoming,
            all_arcs,
            queued_arcs,
            queue,
        }
    }
    fn get(&self, id: ArcID) -> Option<Arc> {
        self.all_arcs.get(id.0).copied()
    }

    fn set_queued(&mut self, id: ArcID, queued: bool) -> bool {
        if let Some(entry) = self.queued_arcs.get_mut(id.0) {
            *entry = queued;
            true
        } else {
            false
        }
    }

    // false if the propagation is not consistent.
    pub(crate) fn propagate<K, D>(
        &mut self,
        variables: &mut VariableProvider<D, K>,
        arc_source: Option<VariableID>, // None = ALL
        constraints: &(impl ConstraintProvider<D, K> + ?Sized),
        trail: &mut Trail<D>,
    ) -> bool
    where
        D: DomainType,
        K: IdentifierType,
    {
        self.queue.clear();

        match arc_source {
            None => {
                self.queued_arcs.fill(true);
                self.queue.extend((0..self.all_arcs.len()).map(ArcID));
            }
            Some(var) => {
                self.queued_arcs.fill(false);
                if let Some(arcs) = self.incoming.get(var.index) {
                    for &arc_id in arcs {
                        if let Some(queued) = self.queued_arcs.get_mut(arc_id.0)
                            && !*queued
                        {
                            *queued = true;
                            self.queue.push_back(arc_id);
                        }
                    }
                }
            }
        }

        while let Some(arc_id) = self.queue.pop_front() {
            if let Some(arc) = self.get(arc_id) {
                self.set_queued(arc_id, false);

                if revise(variables, constraints, arc.0, arc.1, trail) {
                    if let Some(x_var) = variables.get_var(arc.0)
                        && !x_var.is_consistent()
                    {
                        return false;
                    }

                    if let Some(neighbors) = self.incoming.get(arc.0.index) {
                        for &to_add in neighbors {
                            if let Some(queued) = self.queued_arcs.get_mut(to_add.0)
                                && !*queued
                            {
                                *queued = true;
                                self.queue.push_back(to_add);
                            }
                        }
                    }
                }
            }
        }

        true
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn validate_ac3() {
        let mut variables = VariableProvider::from([('a', vec![1, 2, 3]), ('b', vec![1, 2, 3])]);
        let a = variables.find_id('a').unwrap();
        let b = variables.find_id('b').unwrap();
        let constraints = HashMap::from([
            ((a, b), new_constraint(|a, b| a == b && *a < 2)),
            ((b, a), new_constraint(|a, b| a == b && *b < 2)),
        ]);
        let mut trail = Trail::new();
        let arcs = vec![(a, b), (b, a)];
        ac3(&mut variables, &arcs, &constraints, &mut trail);
        assert!(variables.get_var(a).unwrap().possible_values().eq(&vec!(1)));
        assert!(variables.get_var(b).unwrap().possible_values().eq(&vec!(1)));
    }

    #[test]
    fn revise_shrinks_domain_based_on_constraints() {
        let mut variables = VariableProvider::from([('a', vec![1, 2, 3]), ('b', vec![2, 3])]);
        let a = variables.find_id('a').unwrap();
        let b = variables.find_id('b').unwrap();

        let constraints = HashMap::from([((a, b), new_constraint(|a, _| *a < 3))]);

        let mut trail = Trail::new();
        assert!(revise(&mut variables, &constraints, a, b, &mut trail));
        assert!(
            variables
                .get_var(a)
                .unwrap()
                .possible_values()
                .eq(&vec!(1, 2))
        );
        assert!(
            variables
                .get_var(b)
                .unwrap()
                .possible_values()
                .eq(&vec!(2, 3))
        );
    }

    #[test]
    fn revise_leaves_domain_unmodified_if_all_constraints_valid() {
        let mut variables = VariableProvider::from([('a', vec![1, 2, 3]), ('b', vec![2, 3])]);

        let a = variables.find_id('a').unwrap();
        let b = variables.find_id('b').unwrap();

        let constraints = HashMap::from([((a, b), new_constraint(|a, _| *a < 5))]);

        let mut trail = Trail::new();
        assert!(!revise(&mut variables, &constraints, a, b, &mut trail));
        assert!(
            variables
                .get_var(a)
                .unwrap()
                .possible_values()
                .eq(&vec!(1, 2, 3))
        );
        assert!(
            variables
                .get_var(b)
                .unwrap()
                .possible_values()
                .eq(&vec!(2, 3))
        );
    }

    #[test]
    fn revise_does_not_change_domain_without_constraints() {
        let mut variables = VariableProvider::from([('a', vec![1, 2, 3]), ('b', vec![2, 3])]);
        let constraints = HashMap::new();

        let a = variables.find_id('a').unwrap();
        let b = variables.find_id('b').unwrap();

        let mut trail = Trail::new();
        assert!(!revise(&mut variables, &constraints, a, b, &mut trail));
        assert!(
            variables
                .get_var(a)
                .unwrap()
                .possible_values()
                .eq(&vec!(1, 2, 3))
        );
        assert!(
            variables
                .get_var(b)
                .unwrap()
                .possible_values()
                .eq(&vec!(2, 3))
        );
    }

    #[test]
    fn revise_can_empty_domain_values() {
        let mut variables = VariableProvider::from([('a', vec![1, 2, 3]), ('b', vec![2, 3])]);

        let a = variables.find_id('a').unwrap();
        let b = variables.find_id('b').unwrap();

        let constraints = HashMap::from([((a, b), new_constraint(|_, _| false))]);

        let mut trail = Trail::new();
        assert!(revise(&mut variables, &constraints, a, b, &mut trail));
        assert!(
            !variables.get_var(a).unwrap().is_consistent(),
            "is consistent? {:#?}",
            variables.get_var(a)
        );
    }
}
