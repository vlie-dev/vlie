//! verdict: kotlinc 2.4.20 accept h=0e7e04aebb70be6f
//! tests: K03001 inherited-overloads-from-class-file
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/a/Arg.java =====
package a;

public class Arg {}

// ===== file: classpath/lib/b/Arg.java =====
package b;

public class Arg {}

// ===== file: classpath/lib/p/Base.java =====
package p;

public class Base {
    public static void call(a.Arg value) {}
}

// ===== file: classpath/lib/p/Sub.java =====
package p;

public class Sub extends Base {
    public static void call(b.Arg value) {}
}

// ===== file: q/Use.kt =====
package q

import p.Sub.call

fun use(first: a.Arg, second: b.Arg) {
    call(first)
    call(second)
}
