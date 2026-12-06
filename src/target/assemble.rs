//! Lowers a module's functions and appends a backend's helpers; both backends share it.

use std::collections::HashMap;

use crate::ir::{Function, Module};

/// One function or helper of the executable, in layout order.
pub struct Assembled<I> {
    pub name: String,
    pub code: Vec<I>,
}

/// Every routine of the executable in the order it is encoded: the module's functions, then
/// the arithmetic helpers.
pub struct Assembly<I> {
    pub routines: Vec<Assembled<I>>,
}

impl<I: Clone> Assembly<I> {
    /// The routines' instructions, one after another, as they are encoded.
    pub fn code(&self) -> Vec<I> {
        self.routines
            .iter()
            .flat_map(|r| r.code.iter().cloned())
            .collect()
    }
}

/// A backend's lowering of one function, given every callable function's parameter count.
pub type Lower<I> = fn(&Function, &HashMap<String, u32>) -> Result<Vec<I>, String>;

/// What `assemble` needs of a backend.
pub struct Backend<I: 'static> {
    pub lower: Lower<I>,
    pub helpers: fn() -> Vec<I>,
    /// The prefix of the helpers' labels, which no function may use.
    pub prefix: &'static str,
    /// The labels the helpers' routines start at.
    pub entries: &'static [&'static str],
    /// The name an instruction labels, if it is a label.
    pub label: fn(&I) -> Option<&str>,
}

/// Lowers each function and appends the helpers, without encoding anything.
pub fn assemble<I: Clone>(m: &Module, b: &Backend<I>) -> Result<Assembly<I>, String> {
    let params: HashMap<String, u32> = m
        .functions
        .iter()
        .map(|f| (f.name.clone(), f.params))
        .collect();
    if let Some(f) = m.functions.iter().find(|f| f.name.starts_with(b.prefix)) {
        return Err(format!(
            "function {} uses the reserved {} prefix",
            f.name, b.prefix
        ));
    }
    let mut routines = Vec::new();
    for f in &m.functions {
        routines.push(Assembled {
            name: f.name.clone(),
            code: (b.lower)(f, &params)?,
        });
    }
    let mut helpers: Vec<Assembled<I>> = Vec::new();
    for x in (b.helpers)() {
        if let Some(l) = (b.label)(&x).filter(|l| b.entries.contains(l)) {
            helpers.push(Assembled {
                name: l.to_string(),
                code: Vec::new(),
            });
        }
        helpers
            .last_mut()
            .ok_or("the arithmetic helpers do not start with a label")?
            .code
            .push(x);
    }
    routines.extend(helpers);
    Ok(Assembly { routines })
}
