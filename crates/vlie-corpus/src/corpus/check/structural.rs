// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(crate) fn find_first_diff(source: &str, reconstructed: &str) -> Option<usize> {
    let source_bytes = source.as_bytes();
    let reconstructed_bytes = reconstructed.as_bytes();
    for index in 0..source_bytes.len().min(reconstructed_bytes.len()) {
        if source_bytes[index] != reconstructed_bytes[index] {
            return Some(index);
        }
    }
    if source_bytes.len() != reconstructed_bytes.len() {
        return Some(source_bytes.len().min(reconstructed_bytes.len()));
    }
    None
}

pub(crate) fn panic_to_string(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|value| value.to_string())
        })
        .unwrap_or_else(|| "unknown panic".to_string())
}
