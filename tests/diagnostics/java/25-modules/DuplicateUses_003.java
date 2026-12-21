//! verdict: javac 25.0.5 reject h=26206ef0ea601d00 compiler.err.duplicate.uses@5:47
// ===== file: x/com/svc/Foo.java =====
package com.svc; public interface Foo {}
// ===== file: x/module-info.java =====
module x { exports com.svc; uses com.svc.Foo; uses com.svc.Foo; }
                                           // ^^^^^^^^^^^^^^^^^ J25008 same-service-twice
