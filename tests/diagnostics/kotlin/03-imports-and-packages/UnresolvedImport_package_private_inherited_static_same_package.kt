//! verdict: kotlinc 2.4.20 accept h=27b7e7a05ad88301
//! tests: K03001 package-private-inherited-static-same-package
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/p/Base.java =====
package p;

public class Base {
    static void local() {}
    protected static void guarded() {}
}

// ===== file: classpath/lib/p/Sub.java =====
package p;

public class Sub extends Base {}

// ===== file: p/Use.kt =====
package p

import p.Sub.guarded
import p.Sub.local

fun use() {
    local()
    guarded()
}
