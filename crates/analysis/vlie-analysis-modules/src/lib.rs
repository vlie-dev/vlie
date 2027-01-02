// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JPMS module graph, module visibility, and module descriptor checks.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | An installed module path makes its automatic module observable; a classpath-only copy remains absent. | incremental recomputation | REQ-6964 | `tests/crates/vlie-analysis-tests/tests/it/module_graph_readability.rs::a_module_path_dependency_leaves_only_the_absent_module_unresolved` |

pub mod module_graph;

pub mod modules;
