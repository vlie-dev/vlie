// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::hash::{DefaultHasher, Hash, Hasher};

use vlie_extension_abi::{Dependency, NodeId};

fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

#[test]
fn abi_node_ids_preserve_the_full_unsigned_index() {
    for id in [0, 1, i32::MAX as u32, i32::MAX as u32 + 1, u32::MAX] {
        let node = NodeId(id);
        assert_eq!(node.0, id);
        assert_eq!(node, NodeId(id));
        assert_eq!(hash(&node), hash(&NodeId(id)));
        assert_ne!(node, NodeId(id.wrapping_add(1)));
    }
}

#[test]
fn abi_dependency_identity_includes_all_three_coordinates() {
    let dep = Dependency {
        group: "com.example".into(),
        artifact: "library".into(),
        version: "0.1.0".into(),
    };
    assert_eq!(dep, dep.clone());
    assert_eq!(hash(&dep), hash(&dep.clone()));
    let variants = [
        Dependency {
            group: "org.example".into(),
            ..dep.clone()
        },
        Dependency {
            artifact: "Library".into(),
            ..dep.clone()
        },
        Dependency {
            version: "0.1.1".into(),
            ..dep.clone()
        },
    ];
    for alternative in variants {
        assert_ne!(dep, alternative);
    }
}
