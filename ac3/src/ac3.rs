use std::{
    collections::{HashMap, VecDeque},
    fmt::{Debug, Display},
    hash::Hash,
};

use crate::variable_provider::{Variable, VariableID, VariableProvider};

pub trait DomainType: Eq + Copy + Debug {}
pub trait IdentifierType: Eq + Hash + Ord + Copy + Display + Debug {}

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
pub trait ConstraintProvider<D, K> {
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

pub fn constraint<D, K, F>(f: F) -> F
where
    F: Fn(&Variable<D, K>, &D, &Variable<D, K>, &D) -> bool,
{
    f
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
    use rstest::rstest;
    use std::collections::HashMap;

    #[rstest]
    #[case::shrinks_domain_based_on_constraints(
        vec![1, 2, 3],
        vec![2, 3],
        Some(new_constraint(|a, _| *a < 3)),
        true,
        vec![1, 2],
        vec![2, 3],
        vec![3],
    )]
    #[case::leaves_domain_unmodified_if_all_constraints_valid(
        vec![1, 2, 3],
        vec![2, 3],
        Some(new_constraint(|a, _| *a < 5)),
        false,
        vec![1, 2, 3],
        vec![2, 3],
        vec![],
    )]
    #[case::does_not_change_domain_without_constraints(
        vec![1, 2, 3],
        vec![2, 3],
        None,
        false,
        vec![1, 2, 3],
        vec![2, 3],
        vec![],
    )]
    #[case::can_empty_domain_values(
        vec![1, 2, 3],
        vec![2, 3],
        Some(new_constraint(|_, _| false)),
        true,
        vec![],
        vec![2, 3],
        vec![1, 2, 3],
    )]
    fn revise(
        #[case] a_domain: Vec<i32>,
        #[case] b_domain: Vec<i32>,
        #[case] rule: Option<Constraint<i32>>,
        #[case] expected_revised: bool,
        #[case] expected_a: Vec<i32>,
        #[case] expected_b: Vec<i32>,
        #[case] expected_trail_values: Vec<i32>,
    ) {
        let mut variables = VariableProvider::<i32, char>::default();
        let a = variables.add_var('a', a_domain).unwrap();
        let b = variables.add_var('b', b_domain).unwrap();

        let mut constraints = HashMap::new();
        if let Some(f) = rule {
            constraints.insert((a, b), f);
        }

        let mut trail = Trail::new();
        let revised = super::revise(&mut variables, &constraints, a, b, &mut trail);

        assert_eq!(revised, expected_revised, "revised flag");
        assert_eq!(
            variables.get_var(a).unwrap().possible_values(),
            expected_a.as_slice(),
            "a domain",
        );
        assert_eq!(
            variables.get_var(b).unwrap().possible_values(),
            expected_b.as_slice(),
            "b domain",
        );
        let pruned: Vec<i32> = trail.into_iter().map(|(_, val)| val).collect();
        assert_eq!(pruned, expected_trail_values);
    }

    struct NotEqual;
    impl ConstraintProvider<i32, char> for NotEqual {
        fn check(
            &self,
            _a: &Variable<i32, char>,
            a_value: &i32,
            _b: &Variable<i32, char>,
            b_value: &i32,
        ) -> bool {
            a_value != b_value
        }
    }

    #[rstest]
    #[case::custom_struct_via_box_constraint_provider(
        vec![('a', vec![1]), ('b', vec![1, 2])],
        vec![('a', 'b'), ('b', 'a')],
        Box::new(NotEqual),
        vec![('a', vec![1]), ('b', vec![2])],
    )]
    #[case::closure_via_constraint_helper(
        vec![('a', vec![1, 2, 3]), ('b', vec![2, 3])],
        vec![('a', 'b'), ('b', 'a')],
        Box::new(constraint(|_, av, _, bv| av < bv)),
        vec![('a', vec![1, 2]), ('b', vec![])],
    )]
    #[case::hash_map_of_directional_constraints(
        vec![('a', vec![1, 2, 3]), ('b', vec![1, 2, 3])],
        vec![('a', 'b'), ('b', 'a')],
        Box::new(HashMap::from([
                ((VariableID{index: 0}, VariableID{index: 1}), new_constraint(|av, bv| av == bv && *av < 2)),
                ((VariableID{index: 1}, VariableID{index: 0}), new_constraint(|bv, av| bv == av && *bv < 2)),
        ])),
        vec![('a', vec![1]), ('b', vec![1])],
    )]
    #[case::empty_hash_map_leaves_domains_unchanged(
        vec![('a', vec![1, 2, 3]), ('b', vec![2, 3])],
        vec![('a', 'b'), ('b', 'a')],
        Box::new(HashMap::new()),
        vec![('a', vec![1, 2, 3]), ('b', vec![2, 3])],
    )]
    #[case::unsatisfiable_constraint_wipes_out_domain(
        vec![('a', vec![1, 2, 3]), ('b', vec![2, 3])],
        vec![('a', 'b'), ('b', 'a')],
        Box::new(constraint(|_, _, _, _| false)),
        vec![('a', vec![]), ('b', vec![2, 3])],
    )]
    #[case::three_variable_transitive_cascade_re_queues_incoming_arcs(
        vec![('a', vec![1, 2, 3]), ('b', vec![1, 2, 3]), ('c', vec![3])],
        vec![('a', 'b'), ('b', 'a'), ('b', 'c'), ('c', 'b')],
        Box::new(constraint(|_, av, _, bv| av == bv)),
        vec![('a', vec![3]), ('b', vec![3]), ('c', vec![3])],
    )]
    #[case::deduplicate_input_arcs(
        vec![('a', vec![1]), ('b', vec![1, 2])],
        vec![('a', 'b'), ('b', 'a'), ('b', 'a'), ('b', 'a')],
        Box::new(NotEqual),
        vec![('a', vec![1]), ('b', vec![2])],
    )]
    #[case::diamond_graph_propagates_across_overlapping_paths(
        vec![
            ('a', vec![1, 2, 3]),
            ('b', vec![1, 2, 3]),
            ('c', vec![1, 2, 3]),
            ('d', vec![2]),
        ],
        vec![
            ('a', 'b'),
            ('b', 'a'),
            ('a', 'c'),
            ('c', 'a'),
            ('b', 'd'),
            ('d', 'b'),
            ('c', 'd'),
            ('d', 'c'),
        ],
        Box::new(constraint(|_, av, _, bv| av == bv)),
        vec![
            ('a', vec![2]),
            ('b', vec![2]),
            ('c', vec![2]),
            ('d', vec![2]),
        ],
    )]
    fn ac3(
        #[case] vars: Vec<(char, Vec<i32>)>,
        #[case] arcs: Vec<(char, char)>,
        #[case] provider: Box<dyn ConstraintProvider<i32, char>>,
        #[case] expected: Vec<(char, Vec<i32>)>,
    ) {
        let mut variables = VariableProvider::default();
        for (name, domain) in vars {
            variables.add_var(name, domain).unwrap();
        }

        let arcs: Vec<Arc> = arcs
            .into_iter()
            .map(|(from, to)| {
                (
                    variables.find_id(from).unwrap(),
                    variables.find_id(to).unwrap(),
                )
            })
            .collect();

        let mut trail = Trail::new();
        super::ac3(&mut variables, &arcs, &provider, &mut trail);

        for (name, expected_domain) in expected {
            let var = variables.find_var(name).unwrap();
            assert_eq!(
                var.possible_values(),
                expected_domain.as_slice(),
                "failed var '{name}'",
            );
        }
    }
}
