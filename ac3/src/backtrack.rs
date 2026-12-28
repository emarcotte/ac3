use crate::ac3::{ConstraintProvider, DomainType, IdentifierType, Trail};
use crate::variable_provider::{VariableID, VariableProvider};
use rand::Rng;
use rand::seq::IndexedRandom;

/// Tracking state for the search algorithm to undo itself.
#[derive(Debug)]
struct State<D> {
    variable_id: VariableID,
    trail_checkpoint: usize,
    untested: Vec<D>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Solution {
    Consistent,
    NoSolution,
}

fn restore_trail<D, K>(
    variables: &mut VariableProvider<D, K>,
    trail: &mut Trail<D>,
    checkpoint: usize,
) where
    D: DomainType,
    K: IdentifierType,
{
    while trail.len() > checkpoint {
        if let Some((var_id, val)) = trail.pop()
            && let Some(var) = variables.get_var_mut(var_id)
        {
            var.possible_values_mut().push(val);
        }
    }
}

#[must_use]
pub fn reduce<K, D>(
    variables: &mut VariableProvider<D, K>,
    arcs: &[(VariableID, VariableID)],
    constraints: &(impl ConstraintProvider<D, K> + ?Sized),
    rng: &mut (impl Rng + ?Sized),
) -> Solution
where
    K: IdentifierType,
    D: DomainType,
{
    let mut backtrack: Vec<State<D>> = vec![];
    let mut trail = Trail::new();
    let graph = crate::ac3::ArcGraph::new(arcs);

    let mut pending_arcs: &[(VariableID, VariableID)] = arcs;

    loop {
        // First, try to make domains consistent.
        let consistent = graph.propagate(variables, pending_arcs, constraints, &mut trail);

        // Second, if any variable hit 0 values, backtrack immediately.
        if !consistent {
            loop {
                let Some(mut prev) = backtrack.pop() else {
                    return Solution::NoSolution;
                };

                // Restore saved state.
                restore_trail(variables, &mut trail, prev.trail_checkpoint);

                // Choose from the untested values, if there are any.
                if let Some(selected) = prev.untested.choose(rng).copied() {
                    prev.untested.retain(|dv| *dv != selected);
                    let checkpoint = trail.len();

                    if let Some(v) = variables.get_var_mut(prev.variable_id) {
                        v.retain(|dv| {
                            if *dv == selected {
                                true
                            } else {
                                trail.push((prev.variable_id, *dv));
                                false
                            }
                        });

                        prev.trail_checkpoint = checkpoint;
                        // Only check the arcs to the changed var.
                        pending_arcs = graph.incoming_to(prev.variable_id);
                        backtrack.push(prev);
                        break;
                    }
                }
                // If `prev.untested` was empty, the inner loop keeps popping up the stack!
            }
        }
        // Third, search for the most constrained unsolved variable and try to choose a value for it.
        else if let Some(v) = variables.next_reducable_variable() {
            if let Some(reducable) = variables.get_var_mut(v)
                && let Some(selected) = reducable.choose(rng)
            {
                let untested = reducable
                    .possible_values()
                    .iter()
                    .filter(|dv| selected != **dv)
                    .copied()
                    .collect();

                let checkpoint = trail.len();
                let var_index = reducable.index;
                reducable.retain(|dv| {
                    if *dv == selected {
                        true
                    } else {
                        trail.push((var_index, *dv));
                        false
                    }
                });

                // Only check neighbors of our guessed var
                pending_arcs = graph.incoming_to(reducable.index);
                backtrack.push(State {
                    variable_id: reducable.index,
                    trail_checkpoint: checkpoint,
                    untested,
                });
            }
        }
        // Finally, if everything is consistent and no variables have >1 value, we found a solution.
        else {
            return Solution::Consistent;
        }
    }
}

#[cfg(test)]
mod test {
    use rand::rngs::SmallRng;
    use rand_seeder::Seeder;

    use crate::{
        ac3::{ConstraintProvider, Trail},
        backtrack::Solution,
        variable_provider::{Variable, VariableID, VariableProvider},
    };

    use super::reduce;

    fn simple_rng(seed_str: &str) -> SmallRng {
        Seeder::from(seed_str).into_rng()
    }

    struct TestCase {
        arcs: Vec<(VariableID, VariableID)>,
        variables: VariableProvider<char, i32>,
    }

    struct StaticConstraints {}
    impl ConstraintProvider<char, i32> for StaticConstraints {
        fn check(
            &self,
            a: &Variable<char, i32>,
            a_value: &char,
            b: &Variable<char, i32>,
            b_value: &char,
        ) -> bool {
            let m = if a.identifier % 2 == 0 && b.identifier % 2 == 0 {
                a_value == b_value
            } else {
                a_value != b_value
            };
            println!(
                "Does {}/{} vs {}/{} match? {}",
                a.identifier, a_value, b.identifier, b_value, m
            );
            m
        }
    }

    fn build_test_case() -> TestCase {
        let tiles = ('a'..='z').collect::<Vec<char>>();

        let mut variables = VariableProvider::default();
        let v1 = variables.add_var(0, tiles.clone()).unwrap();
        let v2 = variables.add_var(1, tiles.clone()).unwrap();
        let v3 = variables.add_var(2, tiles.clone()).unwrap();
        let v4 = variables.add_var(3, tiles.clone()).unwrap();
        let v5 = variables.add_var(4, tiles.clone()).unwrap();
        let v6 = variables.add_var(5, tiles.clone()).unwrap();

        // assume its adjacency like:
        // v1 v2
        // v3 v4
        // v5 v6
        let arcs = vec![
            (v1, v2),
            (v1, v3),
            (v2, v1),
            (v2, v4),
            (v3, v1),
            (v3, v4),
            (v3, v5),
            (v4, v2),
            (v4, v3),
            (v4, v6),
            (v5, v3),
            (v5, v6),
            (v6, v4),
            (v6, v5),
        ];
        TestCase { arcs, variables }
    }

    #[test]
    fn backtrack_1() {
        let mut rng = simple_rng("hello ");
        let TestCase {
            arcs,
            mut variables,
        } = build_test_case();

        assert_eq!(
            Solution::Consistent,
            reduce(&mut variables, &arcs, &StaticConstraints {}, &mut rng,)
        );
        println!(
            "{}, {}",
            variables.find_var(0).unwrap().possible_values()[0],
            variables.find_var(1).unwrap().possible_values()[0]
        );
        println!(
            "{}, {}",
            variables.find_var(2).unwrap().possible_values()[0],
            variables.find_var(3).unwrap().possible_values()[0]
        );
        println!(
            "{}, {}",
            variables.find_var(4).unwrap().possible_values()[0],
            variables.find_var(5).unwrap().possible_values()[0]
        );
    }

    /*
    #[test]
    fn backtrack_inconsistent() {
        // TODO: This test makes wild assumptions about the tileset. It's basic
        // intention is to exercise a bit of the backtracking logic since I am
        // not sure the best way to exercise it programmatically...
        let mut rng = simple_rng("hello world oasdf");
        let TestCase {
            tiles,
            mut arcs,
            mut domains,
        } = build_domain(5, 5);

        let reduction = reduce(&mut domains, &mut arcs, &tiles, &mut rng);
        assert_eq!(reduction, Solution::Consistent);
        assert_eq!(
            vec!(3, 8, 5, 2, 8, 0, 8, 5, 2, 8, 1, 7, 9, 3, 7, 2, 0, 6, 4, 1, 3, 0, 8, 5, 2),
            reduced_domains(domains),
        );
    }
    */

    #[test]
    fn restore_trail() {
        let TestCase {
            mut variables,
            arcs: _,
        } = build_test_case();

        let v0 = variables.find_var(0).unwrap().index;
        variables
            .get_var_mut(v0)
            .unwrap()
            .replace_possible_values(vec!['b']);

        let mut trail = Trail::from(&[(v0, 'a'), (v0, 'c')]);
        let checkpoint = 1;

        super::restore_trail(&mut variables, &mut trail, checkpoint);
        let got = variables.get_var(v0).unwrap();
        assert_eq!(got.possible_values(), vec!('b', 'c'));
    }
}
