use std::{
    collections::HashMap,
    fmt::{Debug, Display},
    hash::{BuildHasher, Hash},
};

use crate::ac3::{Arc, Constraint, ConstraintProvider, DomainType, IdentifierType};
use crate::variable_provider::Variable;

impl<T> DomainType for T where T: Copy + Eq + Debug {}
impl<T> IdentifierType for T where T: Copy + Eq + Hash + Ord + Display + Debug {}

// TODO: A constraint database could probably avoid the hash structure by scanning relationships
// more efficient... maybe tied directly to arc list?
impl<K, D, S1> ConstraintProvider<D, K> for HashMap<Arc, Constraint<D>, S1>
where
    S1: BuildHasher,
    D: DomainType,
    K: IdentifierType,
{
    fn check(&self, a: &Variable<D, K>, av: &D, b: &Variable<D, K>, bv: &D) -> bool {
        // TODO: Default is to be unconstrained, i guess.
        self.get(&(a.index, b.index))
            .is_none_or(|checker: &Constraint<D>| checker(av, bv))
    }
}

/// Allow for directly implementing a singular constraint as a function.
impl<D, K, F> ConstraintProvider<D, K> for F
where
    D: DomainType,
    K: IdentifierType,
    F: Fn(&Variable<D, K>, &D, &Variable<D, K>, &D) -> bool,
{
    fn check(&self, a: &Variable<D, K>, a_value: &D, b: &Variable<D, K>, b_value: &D) -> bool {
        (self)(a, a_value, b, b_value)
    }
}

/// Allow us to take a Box'd constraint provider as a provider.
impl<D, K> ConstraintProvider<D, K> for Box<dyn ConstraintProvider<D, K> + '_> {
    fn check(&self, a: &Variable<D, K>, a_value: &D, b: &Variable<D, K>, b_value: &D) -> bool {
        (**self).check(a, a_value, b, b_value)
    }
}
