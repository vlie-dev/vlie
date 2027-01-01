// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Computes the lookup key for cached extension operator candidates.

use vlie_name_resolution::ResolvedName;

use vlie_inference_overload_applicability::receiver_reachability::Reached;

/// What an operator's call selects.
use vlie_inference_receiver_lookup::operator_candidate_shapes::ExtensionCacheKey;

/// Extension cache key.
pub fn extension_cache_key<'db>(name: &Reached<'db>) -> Option<ExtensionCacheKey<'db>> {
    let dispatch = name.dispatch_type();
    Some(match name.name {
        ResolvedName::Local(binding) => ExtensionCacheKey::Local(binding),
        ResolvedName::Captured { owner, binding } => ExtensionCacheKey::Captured(owner, binding),
        ResolvedName::Member {
            owner,
            member_index,
        } => ExtensionCacheKey::Member(owner, member_index, dispatch),
        ResolvedName::Extension {
            receiver,
            member_index,
        } => ExtensionCacheKey::Extension(receiver, member_index, dispatch),
        ResolvedName::TopLevelFn { file, item_index } => {
            ExtensionCacheKey::TopLevelFn(file, item_index)
        }
        _ => return None,
    })
}
