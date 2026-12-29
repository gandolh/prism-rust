---
title: The notices leave out Rust's own library and the Windows runtime
created: 2026-12-28
status: promoted
---

# The notices leave out Rust's own library and the Windows runtime

Promoted to [task 38](../briefs/todo/38-the-notices-name-rusts-library-and-windows-runtime.md) on 2026-12-29.

`cargo xtask dist` writes the third-party notices from the crates in `Cargo.lock` ([releasing.md](../wiki/releasing.md)).
Two things that are linked into every program are not crates there, so the notices don't name them: Rust's standard
library (MIT or Apache-2.0, with the licences of what it carries) and, in the Windows program, llvm-mingw's runtime
(mingw-w64's and compiler-rt's licences). Noticed while brief 30 was built.

## What to do then

Before the first archive is given to anybody: add both to the notices with their licence texts, from the toolchain that
built the program, and a test that the Windows notices name the runtime.
