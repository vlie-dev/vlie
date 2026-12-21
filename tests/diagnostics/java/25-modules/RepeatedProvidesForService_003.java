//! verdict: javac 25.0.5 reject h=15e533122c5be388 compiler.err.repeated.provides.for.service@9:69
// ===== file: x/com/Svc.java =====
package com; public interface Svc {}
// ===== file: x/com/Impl.java =====
package com; public class Impl implements Svc {}
// ===== file: x/com/Other.java =====
package com; public class Other implements Svc {}
// ===== file: x/module-info.java =====
module x { exports com; provides com.Svc with com.Impl; provides com.Svc with com.Other; }
                                                     // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J25009 two-provides-one-service
