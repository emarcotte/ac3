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
    use std::collections::HashMap;

    #[test]
    fn revise() {
        struct TestCase {
            name: &'static str,
            a_domain: Vec<i32>,
            b_domain: Vec<i32>,
            rule: Option<fn(&i32, &i32) -> bool>,
            expected_revised: bool,
            expected_a: Vec<i32>,
            expected_b: Vec<i32>,
            expected_trail_values: Vec<i32>,
        }

        let cases = [
            TestCase {
                name: "shrinks domain based on constraints",
                a_domain: vec![1, 2, 3],
                b_domain: vec![2, 3],
                rule: Some(|a, _| *a < 3),
                expected_revised: true,
                expected_a: vec![1, 2],
                expected_b: vec![2, 3],
                expected_trail_values: vec![3],
            },
            TestCase {
                name: "leaves domain unmodified if all constraints valid",
                a_domain: vec![1, 2, 3],
                b_domain: vec![2, 3],
                rule: Some(|a, _| *a < 5),
                expected_revised: false,
                expected_a: vec![1, 2, 3],
                expected_b: vec![2, 3],
                expected_trail_values: vec![],
            },
            TestCase {
                name: "does not change domain without constraints",
                a_domain: vec![1, 2, 3],
                b_domain: vec![2, 3],
                rule: None,
                expected_revised: false,
                expected_a: vec![1, 2, 3],
                expected_b: vec![2, 3],
                expected_trail_values: vec![],
            },
            TestCase {
                name: "can empty domain values",
                a_domain: vec![1, 2, 3],
                b_domain: vec![2, 3],
                rule: Some(|_, _| false),
                expected_revised: true,
                expected_a: vec![],
                expected_b: vec![2, 3],
                expected_trail_values: vec![1, 2, 3],
            },
        ];

        for case in cases {
            let mut variables = VariableProvider::<i32, char>::default();
            let a = variables.add_var('a', case.a_domain).unwrap();
            let b = variables.add_var('b', case.b_domain).unwrap();

            let mut constraints = HashMap::new();
            if let Some(f) = case.rule {
                constraints.insert((a, b), new_constraint(f));
            }

            let mut trail = Trail::new();
            let revised = super::revise(&mut variables, &constraints, a, b, &mut trail);

            assert_eq!(
                revised, case.expected_revised,
                "revised flag: {}",
                case.name
            );
            assert_eq!(
                variables.get_var(a).unwrap().possible_values(),
                case.expected_a.as_slice(),
                "a domain: {}",
                case.name
            );
            assert_eq!(
                variables.get_var(b).unwrap().possible_values(),
                case.expected_b.as_slice(),
                "b domain: {}",
                case.name
            );
            let pruned: Vec<i32> = trail.into_iter().map(|(_, val)| val).collect();
            assert_eq!(pruned, case.expected_trail_values, "trail: {}", case.name);
        }
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "TODO: Switch to rstest to describe the table"
    )]
    fn ac3() {
        use crate::variable_provider::Variable;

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

        struct TestCase {
            name: &'static str,
            vars: Vec<(char, Vec<i32>)>,
            arcs: Vec<(char, char)>,
            provider: Box<dyn ConstraintProvider<i32, char>>,
            expected: Vec<(char, Vec<i32>)>,
        }

        let id = |idx: usize| VariableID { index: idx };
        let (a, b) = (id(0), id(1));

        let cases: [TestCase; 8] = [
            TestCase {
                name: "custom struct via Box<dyn ConstraintProvider>",
                vars: vec![('a', vec![1]), ('b', vec![1, 2])],
                arcs: vec![('a', 'b'), ('b', 'a')],
                provider: Box::new(NotEqual),
                expected: vec![('a', vec![1]), ('b', vec![2])],
            },
            TestCase {
                name: "closure via constraint() helper",
                vars: vec![('a', vec![1, 2, 3]), ('b', vec![2, 3])],
                arcs: vec![('a', 'b'), ('b', 'a')],
                provider: Box::new(constraint(|_, av, _, bv| av < bv)),
                expected: vec![('a', vec![1, 2]), ('b', vec![])],
            },
            TestCase {
                name: "HashMap of directional constraints",
                vars: vec![('a', vec![1, 2, 3]), ('b', vec![1, 2, 3])],
                arcs: vec![('a', 'b'), ('b', 'a')],
                provider: Box::new(HashMap::from([
                    ((a, b), new_constraint(|av, bv| av == bv && *av < 2)),
                    ((b, a), new_constraint(|bv, av| bv == av && *bv < 2)),
                ])),
                expected: vec![('a', vec![1]), ('b', vec![1])],
            },
            TestCase {
                name: "empty HashMap leaves domains unchanged",
                vars: vec![('a', vec![1, 2, 3]), ('b', vec![2, 3])],
                arcs: vec![('a', 'b'), ('b', 'a')],
                provider: Box::new(HashMap::new()),
                expected: vec![('a', vec![1, 2, 3]), ('b', vec![2, 3])],
            },
            TestCase {
                name: "unsatisfiable constraint wipes out domain",
                vars: vec![('a', vec![1, 2, 3]), ('b', vec![2, 3])],
                arcs: vec![('a', 'b'), ('b', 'a')],
                provider: Box::new(constraint(|_, _, _, _| false)),
                expected: vec![('a', vec![]), ('b', vec![2, 3])],
            },
            TestCase {
                name: "3-variable transitive cascade re-queues incoming arcs",
                vars: vec![('a', vec![1, 2, 3]), ('b', vec![1, 2, 3]), ('c', vec![3])],
                arcs: vec![('a', 'b'), ('b', 'a'), ('b', 'c'), ('c', 'b')],
                provider: Box::new(constraint(|_, av, _, bv| av == bv)),
                expected: vec![('a', vec![3]), ('b', vec![3]), ('c', vec![3])],
            },
            TestCase {
                name: "duplicate arcs in input are deduplicated",
                vars: vec![('a', vec![1]), ('b', vec![1, 2])],
                arcs: vec![('a', 'b'), ('b', 'a'), ('b', 'a'), ('b', 'a')],
                provider: Box::new(NotEqual),
                expected: vec![('a', vec![1]), ('b', vec![2])],
            },
            TestCase {
                name: "diamond graph propagates across overlapping paths",
                vars: vec![
                    ('a', vec![1, 2, 3]),
                    ('b', vec![1, 2, 3]),
                    ('c', vec![1, 2, 3]),
                    ('d', vec![2]),
                ],
                arcs: vec![
                    ('a', 'b'),
                    ('b', 'a'),
                    ('a', 'c'),
                    ('c', 'a'),
                    ('b', 'd'),
                    ('d', 'b'),
                    ('c', 'd'),
                    ('d', 'c'),
                ],
                provider: Box::new(constraint(|_, av, _, bv| av == bv)),
                expected: vec![
                    ('a', vec![2]),
                    ('b', vec![2]),
                    ('c', vec![2]),
                    ('d', vec![2]),
                ],
            },
        ];

        for case in cases {
            let mut variables = VariableProvider::default();
            for (name, domain) in case.vars {
                variables.add_var(name, domain).unwrap();
            }

            let arcs: Vec<Arc> = case
                .arcs
                .into_iter()
                .map(|(from, to)| {
                    (
                        variables.find_id(from).unwrap(),
                        variables.find_id(to).unwrap(),
                    )
                })
                .collect();

            let mut trail = Trail::new();
            super::ac3(&mut variables, &arcs, &case.provider, &mut trail);

            for (name, expected_domain) in case.expected {
                let var = variables.find_var(name).unwrap();
                assert_eq!(
                    var.possible_values(),
                    expected_domain.as_slice(),
                    "failed var '{}' in case: {}",
                    name,
                    case.name
                );
            }
        }
    }
}
