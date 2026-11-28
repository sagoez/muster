use std::{collections::HashSet, slice::Iter};

use getset::Getters;

use crate::{
    config::{PROCESSES_MAX, StartOrderError},
    value::ProcessName,
};

/// Most processes one `after` list may name: every other process of a full
/// project.
pub const START_AFTER_MAX: usize = PROCESSES_MAX - 1;

/// The processes one starts after, in the order they were listed, each once
/// by key. No builder: every way in but [`Self::stored`] refuses a repeat.
#[derive(Clone, Debug, Default, PartialEq, Eq, Getters)]
#[getset(get = "pub")]
pub struct StartAfter {
    /// The processes waited on.
    names: Vec<ProcessName>,
}

impl StartAfter {
    /// The list holding `names` as a person or agent gave them.
    ///
    /// # Errors
    /// Returns [`StartOrderError::Repeated`] for the first name given twice,
    /// and [`StartOrderError::TooMany`] past [`START_AFTER_MAX`].
    pub fn listed(names: impl IntoIterator<Item = ProcessName>) -> Result<Self, StartOrderError> {
        let names: Vec<ProcessName> = names.into_iter().collect();
        if names.len() > START_AFTER_MAX {
            return Err(StartOrderError::TooMany { found: names.len() });
        }
        let mut seen = HashSet::new();
        if let Some(target) = names.iter().find(|name| !seen.insert(name.key())) {
            return Err(StartOrderError::Repeated {
                target: target.clone(),
            });
        }
        Ok(Self { names })
    }

    /// The list as stored, unchecked: the stack's own checks hold it on every
    /// write.
    pub fn stored(names: Vec<ProcessName>) -> Self {
        Self { names }
    }

    /// Whether it names `name`, by key.
    pub fn names_process(&self, name: &ProcessName) -> bool {
        let key = name.key();
        self.names.iter().any(|target| target.key() == key)
    }

    /// The names in the order they were listed.
    pub fn iter(&self) -> Iter<'_, ProcessName> {
        self.names.iter()
    }

    /// Whether it waits on nothing.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

impl<'a> IntoIterator for &'a StartAfter {
    type IntoIter = Iter<'a, ProcessName>;
    type Item = &'a ProcessName;

    /// The names in the order they were listed.
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The process name `raw`.
    fn name(raw: &str) -> ProcessName {
        ProcessName::try_new(raw).unwrap()
    }

    /// A list keeps the order it was given and refuses a name given twice,
    /// by key, naming it.
    #[test]
    fn a_list_keeps_its_order_and_refuses_a_repeat() {
        let listed = StartAfter::listed([name("db"), name("cache")]).unwrap();
        assert_eq!(listed.names(), &[name("db"), name("cache")]);
        assert!(listed.names_process(&name("cache")));
        assert!(!listed.names_process(&name("web")));

        let refused = StartAfter::listed([name("db"), name("cache"), name("db")]).unwrap_err();
        assert_eq!(refused, StartOrderError::Repeated { target: name("db") });
        assert_eq!(refused.to_string(), "'db' is listed twice in after");
        assert!(StartAfter::default().is_empty());
    }

    /// Up to [`START_AFTER_MAX`] names are kept and one more is refused
    /// naming the limit; a repeated overlong name is echoed cut short.
    #[test]
    fn a_list_is_bounded_and_never_echoes_a_huge_name_whole() {
        let names = |count: usize| (0..count).map(|index| name(&format!("p{index}")));
        assert!(StartAfter::listed(names(START_AFTER_MAX)).is_ok());
        assert_eq!(
            StartAfter::listed(names(START_AFTER_MAX + 1)).unwrap_err(),
            StartOrderError::TooMany {
                found: START_AFTER_MAX + 1
            }
        );

        let huge = name(&"x".repeat(10_000));
        let refused = StartAfter::listed([huge.clone(), huge]).unwrap_err();
        assert!(refused.to_string().len() < 200, "{refused}");
    }
}
