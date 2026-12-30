// SPDX-License-Identifier: GPL-3.0-only

//! Ladybird compiles the source into immutable shared memory on Windows.
//! Its handles cannot be passed through the Unix descriptor cache.

use std::ffi::{CStr, CString};
use std::path::Path;

#[derive(Default, PartialEq, Eq)]
pub struct ShieldsRules(CString);

impl From<CString> for ShieldsRules {
    fn from(source: CString) -> Self {
        Self(source)
    }
}

impl std::ops::Deref for ShieldsRules {
    type Target = CStr;

    fn deref(&self) -> &CStr {
        &self.0
    }
}

impl ShieldsRules {
    pub fn private(source: CString) -> Self {
        Self(source)
    }

    pub fn prepare(source: CString, _: &Path, _: bool, publish: impl FnOnce(Self)) {
        publish(Self(source));
    }

    pub(super) fn fd(&self) -> i32 {
        -1
    }
}
