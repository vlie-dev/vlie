//! verdict: kotlinc 2.4.20 reject h=49c83ce098bf347c UNRESOLVED_IMPORT@39:14 INVISIBLE_REFERENCE@40:14 CANNOT_BE_IMPORTED@41:14 INVISIBLE_REFERENCE@42:14 UNRESOLVED_IMPORT@43:14 UNRESOLVED_IMPORT@44:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/p/Base.java =====
package p;

public class Base {
    public static int COUNT = 1;
    public void instance() {}
    private static void hidden() {}
    static void local() {}
    public static class Nested {}
}

// ===== file: classpath/lib/p/Constants.java =====
package p;

public interface Constants {
    int LIMIT = 1;
    static void factory() {}
}

// ===== file: classpath/lib/p/Sub.java =====
package p;

public class Sub extends Base implements Constants {}

// ===== file: q/KotlinSub.kt =====
package q

open class KotlinSub : p.Base()

// ===== file: q/Use.kt =====
package q

import p.Sub.COUNT
import p.Sub.LIMIT
import p.Sub.factory //~ K03001 inherited-interface-static-or-nested
import p.Sub.hidden //~ K04002
import p.Sub.instance //~ K03003
import p.Sub.local //~ K04002
import p.Sub.Nested //~ K03001
import q.KotlinSub.COUNT as ThroughKotlin //~ K03001

fun sum(): Int = COUNT + LIMIT

fun qualified(): Int = p.Sub.COUNT + p.Sub.LIMIT
