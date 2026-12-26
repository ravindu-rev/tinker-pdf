//! What a surface has of a live object of the facade: a thing of its own that
//! holds it, whose object a call may use up
//! (`docs/design/bindings-write.md`, *Live objects*).

use std::fmt;

/// A live object, or the name of the call that used it up.
#[derive(Debug)]
pub struct Held<T> {
    own: Option<T>,
    by: &'static str,
}

impl<T> Held<T> {
    /// `own`, held.
    pub const fn new(own: T) -> Held<T> {
        Held {
            own: Some(own),
            by: "",
        }
    }

    fn spent(&self, name: &str) -> Spent {
        Spent {
            name: name.to_owned(),
            by: self.by,
        }
    }

    /// The object, which the argument `name` is.
    ///
    /// # Errors
    ///
    /// [`Spent`], where a call has used it up.
    pub fn get(&self, name: &str) -> Result<&T, Spent> {
        self.own.as_ref().ok_or_else(|| self.spent(name))
    }

    /// The same, to change.
    ///
    /// # Errors
    ///
    /// As [`Held::get`].
    pub fn get_mut(&mut self, name: &str) -> Result<&mut T, Spent> {
        let spent = self.spent(name);
        self.own.as_mut().ok_or(spent)
    }

    /// The object, which the call `by` uses up.
    ///
    /// # Errors
    ///
    /// As [`Held::get`].
    pub fn take(&mut self, name: &str, by: &'static str) -> Result<T, Spent> {
        let spent = self.spent(name);
        let own = self.own.take().ok_or(spent)?;
        self.by = by;
        Ok(own)
    }
}

/// The refusal of a live object a call has used up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spent {
    /// The argument it was handed in as.
    pub name: String,
    /// The call that used it up.
    pub by: &'static str,
}

impl fmt::Display for Spent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Spent { name, by } = self;
        write!(f, "{name}: this handle was consumed by {by}")
    }
}

impl std::error::Error for Spent {}

/// A type of a surface's own that holds a live object of the facade: its
/// handle on the C ABI, its class in Python and in JavaScript.
pub trait Holds: 'static {
    /// The facade's own type.
    type Of: 'static;

    /// One that holds `of`.
    fn holding(of: Self::Of) -> Self;

    /// The object, for a call that reads it and calls it `name`.
    ///
    /// # Errors
    ///
    /// [`Spent`], where a call has used it up.
    fn lend(&self, name: &str) -> Result<&Self::Of, Spent>;

    /// The same, for a call that changes it.
    ///
    /// # Errors
    ///
    /// As [`Holds::lend`].
    fn change(&mut self, name: &str) -> Result<&mut Self::Of, Spent>;

    /// The object, for the call `by`, which uses it up.
    ///
    /// # Errors
    ///
    /// As [`Holds::lend`].
    fn spend(&mut self, name: &str, by: &'static str) -> Result<Self::Of, Spent>;
}

/// Makes `$own`, a struct whose field `held` is a [`Held`] of the facade's
/// `$of`, hold it.
#[macro_export]
macro_rules! holds {
    ($own:ty, $of:ty) => {
        impl $crate::Holds for $own {
            type Of = $of;

            fn holding(of: $of) -> $own {
                let held = $crate::Held::new(of);
                Self { held }
            }

            fn lend(&self, name: &str) -> Result<&$of, $crate::Spent> {
                self.held.get(name)
            }

            fn change(&mut self, name: &str) -> Result<&mut $of, $crate::Spent> {
                self.held.get_mut(name)
            }

            fn spend(&mut self, name: &str, by: &'static str) -> Result<$of, $crate::Spent> {
                self.held.take(name, by)
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spent_object_says_which_call_used_it_up() {
        let mut held = Held::new(vec![1, 2]);
        held.get_mut("list").expect("it is there").push(3);
        assert_eq!(held.get("list").map(Vec::len), Ok(3));
        assert_eq!(held.take("list", "finish"), Ok(vec![1, 2, 3]));
        let spent = Spent {
            name: "list".to_owned(),
            by: "finish",
        };
        assert_eq!(held.get("list"), Err(spent.clone()));
        assert_eq!(held.get_mut("list"), Err(spent.clone()));
        // The first call that took it is the one it names.
        assert_eq!(held.take("list", "again"), Err(spent.clone()));
        assert_eq!(
            spent.to_string(),
            "list: this handle was consumed by finish"
        );
    }
}
