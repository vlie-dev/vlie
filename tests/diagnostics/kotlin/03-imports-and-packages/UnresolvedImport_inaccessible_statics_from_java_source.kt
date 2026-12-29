//! verdict: kotlinc 2.4.20 reject h=46173c9f3b58871a INVISIBLE_REFERENCE@26:14 INVISIBLE_REFERENCE@27:14 INVISIBLE_REFERENCE@33:5 INVISIBLE_REFERENCE@34:5
//! tests: K03001 inaccessible-statics-from-java-source
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: p/Base.java =====
package p;

public class Base {
    private static void hidden() {}
    static void local() {}
    public static String mixed(String value) { return value; }
}

// ===== file: p/Sub.java =====
package p;

public class Sub extends Base {
    static int mixed(int value) { return value; }
    public static void open() {}
}

// ===== file: q/Use.kt =====
package q

import p.Sub.hidden //~ K04002
import p.Sub.local //~ K04002
import p.Sub.mixed
import p.Sub.open

fun use(): String {
    open()
    hidden() //~ K04002
    local() //~ K04002
    return mixed("x") //~ K46001
}
