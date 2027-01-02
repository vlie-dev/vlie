// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free SyntaxKind taxonomy and token classification for Java and
//! Kotlin.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | `SyntaxKind` occupies two bytes and `Token` occupies eight bytes with `kind` and `len`. | pure data structure or algorithm | REQ-8995 | `tests/crates/vlie-syntax-kind-tests/tests/taxonomy.rs::token_layout_and_construction` |
//! | `SyntaxKind::from_raw` maps every assigned discriminant and rejects every gap across `0..=u16::MAX`. | pure data structure or algorithm | REQ-9008 | `tests/crates/vlie-syntax-kind-tests/tests/taxonomy.rs::from_raw_maps_every_variant_and_rejects_gaps` |
//! | Language keyword and composite node blocks occupy disjoint hex-aligned ranges and `KT_` names match Kotlin blocks. | pure data structure or algorithm | REQ-1525, REQ-8002, REQ-8054, REQ-9000 | `tests/crates/vlie-syntax-kind-tests/tests/reserved_ranges.rs::node_predicates_cover_full_reserved_blocks` |
//! | Classification predicates (`is_trivia`, `is_literal`, `is_keyword`, `is_kotlin_node`, `owns_type_param_list`) match their exact variant sets and stay mutually exclusive across token and node categories. | pure data structure or algorithm | REQ-8054 | `tests/crates/vlie-syntax-kind-tests/tests/taxonomy.rs::classification_predicates_match_exact_sets_across_all_variants` |

mod syntax_kind;
mod token;

pub use syntax_kind::SyntaxKind;
pub use token::Token;
