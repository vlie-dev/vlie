// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use wasmtime::ResourceLimiter;

/// One MiB accommodates compact binaries and caps validation and hashing work.
pub(super) const SOURCE_BYTES: usize = 1024 * 1024;
/// Bound parser container depth to keep translation stacks small.
pub(super) const CONTAINER_DEPTH: usize = 64;
/// Allow 256 structured blocks, including compiler-generated match arms. Raising
/// this cap admits larger matches but increases translation stack pressure.
pub(super) const EXPRESSION_DEPTH: usize = 256;
/// One million fuel units cover small declaration rules and initialization.
/// Raise only with evidence that honest calls need more analysis time.
pub(super) const FUEL: u64 = 1_000_000;
/// Allow 16 MiB across guest modules to fit adapters and small rule data.
pub(super) const MEMORY_BYTES: usize = 16 * 1024 * 1024;
/// Limit each guest-to-host ABI copy to one MiB, even for complex arenas.
pub(super) const HOSTCALL_BYTES: usize = 1024 * 1024;
/// Sixteen MiB of aggregate input lifting per invocation limits repeated copies.
/// One rejected final crossing can lift at most another HOSTCALL_BYTES.
pub(super) const TOTAL_HOSTCALL_BYTES: usize = 16 * HOSTCALL_BYTES;
/// Allow a small resource table while bounding host metadata growth.
pub(super) const COMPONENT_HANDLES: usize = 4096;
/// Reserve 256 KiB for guest recursion, leaving headroom for host frames.
pub(super) const STACK_BYTES: usize = 256 * 1024;
/// Allow typical adapter graphs while bounding runtime instance metadata.
pub(super) const ENTITIES: usize = 32;
/// Allow dispatch tables while bounding their native pointer allocations.
pub(super) const TABLE_ELEMENTS: usize = 16_384;

#[derive(Default)]
pub(super) struct Limits {
    memory: usize,
    table_elements: usize,
    pub(super) exceeded: Option<Exceeded>,
}

#[derive(Debug, thiserror::Error)]
pub(super) enum Exceeded {
    #[error("linear memory exceeded {MEMORY_BYTES} bytes")]
    Memory,
    #[error("table elements exceeded {TABLE_ELEMENTS}")]
    Table,
    #[error("host import input budget exceeded {TOTAL_HOSTCALL_BYTES} bytes")]
    HostInput,
}

impl ResourceLimiter for Limits {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let total = self.memory.saturating_add(desired.saturating_sub(current));
        if total > MEMORY_BYTES {
            self.exceeded = Some(Exceeded::Memory);
            return Err(wasmtime::Error::msg("linear memory limit exceeded"));
        }
        if maximum.is_some_and(|max| desired > max) {
            return Ok(false);
        }
        self.memory = total;
        Ok(true)
    }

    fn memory_grow_failed(&mut self, error: wasmtime::Error) -> wasmtime::Result<()> {
        // Do not continue with a partially charged store after allocation failure.
        Err(error)
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let total = self
            .table_elements
            .saturating_add(desired.saturating_sub(current));
        if total > TABLE_ELEMENTS {
            self.exceeded = Some(Exceeded::Table);
            return Err(wasmtime::Error::msg("table element limit exceeded"));
        }
        if maximum.is_some_and(|max| desired > max) {
            return Ok(false);
        }
        self.table_elements = total;
        Ok(true)
    }

    fn table_grow_failed(&mut self, error: wasmtime::Error) -> wasmtime::Result<()> {
        Err(error)
    }

    fn instances(&self) -> usize {
        ENTITIES
    }
    fn tables(&self) -> usize {
        ENTITIES
    }
    fn memories(&self) -> usize {
        ENTITIES
    }
}
