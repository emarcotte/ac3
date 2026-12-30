use rand::Rng;

use crate::ac3::{DomainType, IdentifierType};
use rand::seq::IndexedRandom;
use std::{collections::HashMap, hash::Hash};

#[derive(Clone, Copy, PartialEq, Hash, Eq, Debug)]
pub struct VariableID {
    pub(crate) index: usize,
}

/// A [`Variable`] is a node in the graph with a set of possible values. In a tile map it might be a
/// single tile, for example.
#[derive(Clone, Debug)]
pub struct Variable<D, K> {
    /// The possible values available to this variable.
    domain: Vec<D>,
    /// How external users refer to this variable.
    pub identifier: K,
    /// Internal tracker for the variable.
    pub(crate) index: VariableID,
}

impl<D, K> Variable<D, K>
where
    D: Copy,
{
    /// Construct A variable from a set of possible values.
    fn new(id: K, index: usize, values: Vec<D>) -> Self {
        Self {
            domain: values,
            identifier: id,
            index: VariableID { index },
        }
    }

    // Check if the variable has any possible valid value remaining.
    pub fn is_consistent(&self) -> bool {
        !self.possible_values().is_empty()
    }

    pub fn possible_values(&self) -> &[D] {
        &self.domain
    }

    pub fn possible_values_mut(&mut self) -> &mut Vec<D> {
        &mut self.domain
    }

    pub fn retain<F>(&mut self, f: F)
    where
        F: FnMut(&D) -> bool,
    {
        self.domain.retain(f);
    }

    /// Select a random possible value.
    pub fn choose<R>(&self, rng: &mut R) -> Option<D>
    where
        R: Rng + ?Sized,
    {
        self.possible_values().choose(rng).copied()
    }

    pub fn replace_possible_values(&mut self, values: Vec<D>) {
        self.domain = values;
    }

    pub fn retain_checked<F>(&mut self, mut f: F)
    where
        F: FnMut(&Self, &D) -> bool,
    {
        let mut values = std::mem::take(&mut self.domain);
        values.retain(|val| f(self, val));
        self.domain = values;
    }
}

/// A [`VariableProvider`] maintains the set of identifiers (type K) mapped to [`Variable`]s as
/// well as their possible values (subset of the full-domain, type D).
#[derive(Clone, Debug)]
pub struct VariableProvider<D, K> {
    identifiers: Vec<Variable<D, K>>,
}

impl<D, K> Default for VariableProvider<D, K> {
    fn default() -> Self {
        Self {
            identifiers: Vec::new(),
        }
    }
}

// TODO: Move to impls
impl<D, K, F> From<F> for VariableProvider<D, K>
where
    D: DomainType,
    K: IdentifierType,
    F: Into<HashMap<K, Vec<D>>>,
{
    fn from(value: F) -> Self {
        let items: HashMap<K, Vec<D>> = value.into();
        Self {
            identifiers: items
                .into_iter()
                .enumerate()
                .map(|(index, (id, values))| Variable::new(id, index, values))
                .collect(),
        }
    }
}
pub(crate) type VariablePairMut<'a, D, K> = (&'a mut Variable<D, K>, &'a Variable<D, K>);

impl<D, K> VariableProvider<D, K>
where
    D: DomainType,
    K: IdentifierType,
{
    /// # Errors
    ///
    /// Fails if the identifier is already in use.
    pub fn add_var(&mut self, id: K, values: Vec<D>) -> Result<VariableID, String> {
        if self
            .identifiers
            .iter()
            .any(|existing| existing.identifier == id)
        {
            Err(format!("Identifier already in use {id}"))
        } else {
            let var = Variable::new(id, self.identifiers.len(), values);
            let var_id = var.index;
            self.identifiers.push(var);
            Ok(var_id)
        }
    }

    /// Replaces the possible values for the given identifier.
    pub fn update_var(&mut self, id: VariableID, values: Vec<D>) {
        if let Some(var) = self.identifiers.get_mut(id.index) {
            var.replace_possible_values(values);
        }
    }

    #[must_use]
    pub fn get_var(&self, index: VariableID) -> Option<&Variable<D, K>> {
        self.identifiers.get(index.index)
    }

    #[must_use]
    pub fn find_var(&self, var: K) -> Option<&Variable<D, K>> {
        self.identifiers.iter().find(|id| id.identifier == var)
    }

    #[must_use]
    pub fn find_id(&self, var: K) -> Option<VariableID> {
        self.identifiers
            .iter()
            .find(|id| id.identifier == var)
            .map(|id| id.index)
    }

    pub(crate) fn next_reducable_variable(&mut self) -> Option<VariableID> {
        self.identifiers
            .iter()
            .filter_map(|v| {
                let len = v.possible_values().len();
                if len > 1 { Some((len, v)) } else { None }
            })
            .min_by(|(a_len, a), (b_len, b)| a_len.cmp(b_len).then(a.identifier.cmp(&b.identifier)))
            .map(|(_, min)| min.index)
    }

    // TODO: No longer needed since i can bail early on a single var... but maybe useful API?
    // pub(crate) fn is_consistent(&self) -> bool {
    //     self.identifiers.iter().all(Variable::is_consistent)
    // }

    #[must_use]
    pub fn get_var_mut(&mut self, index: VariableID) -> Option<&mut Variable<D, K>> {
        self.identifiers.get_mut(index.index)
    }

    // Bit of trickiness to get a mutable ref and a non mutable ref out of the identifiers list at the same time by slicing the var list and gr.
    #[must_use]
    pub(crate) fn get_pair_mut(
        &mut self,
        a: VariableID,
        b: VariableID,
    ) -> Option<VariablePairMut<'_, D, K>> {
        if a.index == b.index
            || a.index >= self.identifiers.len()
            || b.index >= self.identifiers.len()
        {
            return None;
        }
        if a.index < b.index {
            let (left, right) = self.identifiers.split_at_mut(b.index);
            Some((&mut left[a.index], &right[0]))
        } else {
            let (left, right) = self.identifiers.split_at_mut(a.index);
            Some((&mut right[0], &left[b.index]))
        }
    }
}

#[cfg(test)]
mod test {
    use crate::variable_provider::{VariableID, VariableProvider};

    #[test]
    fn get_pair_mut() {
        struct Test {
            name: String,
            vars: (VariableID, VariableID),
            expected: Option<(VariableID, VariableID)>,
        }

        for case in &[
            Test {
                name: String::from("Same ID yields none"),
                vars: (VariableID { index: 0 }, VariableID { index: 0 }),
                expected: None,
            },
            Test {
                name: String::from("Invalid `a` ID yields none"),
                vars: (VariableID { index: 2 }, VariableID { index: 0 }),
                expected: None,
            },
            Test {
                name: String::from("Invalid `b` ID yields none"),
                vars: (VariableID { index: 0 }, VariableID { index: 2 }),
                expected: None,
            },
            Test {
                name: String::from("Gets in order vars"),
                vars: (VariableID { index: 0 }, VariableID { index: 1 }),
                expected: Some((VariableID { index: 0 }, VariableID { index: 1 })),
            },
            Test {
                name: String::from("Gets out of order vars"),
                vars: (VariableID { index: 1 }, VariableID { index: 0 }),
                expected: Some((VariableID { index: 1 }, VariableID { index: 0 })),
            },
        ] {
            let mut vp = VariableProvider::<i32, i32>::default();
            vp.add_var(1, vec![1, 2, 3]).unwrap();
            vp.add_var(2, vec![3, 4, 5]).unwrap();

            let got = vp
                .get_pair_mut(case.vars.0, case.vars.1)
                // Copy into non ref values for comparing.
                .map(|(a, b)| (a.index, b.index));

            assert_eq!(case.expected, got, "{}", case.name);
        }
    }
}
