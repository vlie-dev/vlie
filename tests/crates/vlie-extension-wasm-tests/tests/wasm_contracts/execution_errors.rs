// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_extension_abi::{CallError, PluginFailure};
use vlie_extension_wasm::WasmHost;

#[test]
fn handle_limit_error_surfaces_reason() {
    let mut host = WasmHost::default();
    crate::host::load(&mut host, "p", "(component)").unwrap();
    for (input, reason) in [
        (
            "cannot allocate another handle: store handle limit exceeded",
            "cannot allocate another handle: store handle limit exceeded",
        ),
        (
            "resource limit exceeded: too many memories",
            "resource limit exceeded: too many memories",
        ),
        ("internal detail", "component execution failed"),
    ] {
        let run = host.run("p", "members", &|| false, |_, _| {
            Err::<(), _>(wasmtime::Error::msg(input))
        });
        assert_eq!(
            run.result,
            Err(CallError::Failed(PluginFailure::Error(format!(
                "pack p, rule members: {reason}"
            ))))
        );
    }
}

#[test]
fn invalid_native_resource_growth_aborts_the_invocation_without_continuing() {
    use wasmtime::{Memory, MemoryTypeBuilder, Ref, RefType, Table, TableType};

    let mut host = WasmHost::default();
    crate::host::load(&mut host, "p", "(component)").unwrap();
    let memory_run = host.run::<()>("p", "memory-growth", &|| false, |store, _| {
        // A 32-bit memory with one-byte pages cannot represent 4 GiB.
        // Wasmtime reports invalid growth through the failure callback
        // without attempting that allocation.
        let ty = MemoryTypeBuilder::new().min(1).page_size_log2(0).build()?;
        let memory = Memory::new(&mut *store, ty)?;
        assert_eq!(memory.grow(&mut *store, 1)?, 1);
        assert_eq!(memory.size(&*store), 2);
        let error = memory.grow(&mut *store, u64::from(u32::MAX)).unwrap_err();
        assert_eq!(
            error.root_cause().to_string(),
            "memory growth exceeds memory type's limits"
        );
        Err(error)
    });
    assert_eq!(
        memory_run.result,
        Err(CallError::Failed(PluginFailure::Error(
            "pack p, rule memory-growth: component execution failed".to_owned()
        )))
    );

    let table_run = host.run::<()>("p", "table-growth", &|| false, |store, _| {
        let ty = TableType::new(RefType::FUNCREF, 1, None)?;
        let table = Table::new(&mut *store, ty, Ref::Func(None))?;
        assert_eq!(table.grow(&mut *store, 1, Ref::Func(None))?, 1);
        assert_eq!(table.size(&*store), 2);
        // This overflows Wasmtime's native table size before allocation.
        let error = table
            .grow(&mut *store, u64::MAX, Ref::Func(None))
            .unwrap_err();
        assert_eq!(
            error.root_cause().to_string(),
            "overflow calculating new table size"
        );
        Err(error)
    });
    assert_eq!(
        table_run.result,
        Err(CallError::Failed(PluginFailure::Error(
            "pack p, rule table-growth: component execution failed".to_owned()
        )))
    );
    // Neither failed Store is retained by the host.
    assert_eq!(
        host.run("p", "after-failure", &|| false, |_, _| Ok(()))
            .result,
        Ok(())
    );
}
