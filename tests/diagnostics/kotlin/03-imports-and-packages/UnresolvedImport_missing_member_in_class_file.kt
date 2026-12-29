//! verdict: kotlinc 2.4.20 reject h=df422824e9c0bbe4 UNRESOLVED_IMPORT@22:15
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/p/Matchers.java =====
package p;

public class Matchers {
    public static String eq(String value) { return value; }
    public static int eq(int value) { return value; }
}

// ===== file: classpath/lib/p/Mock.java =====
package p;

public class Mock extends Matchers {}

// ===== file: q/Use.kt =====
package q

import p.Mock.eq
import p.Mock.missing //~ K03001 missing-member-in-class-file

fun text(): String = eq("x") //~ K46001

fun number(): Int = eq(1)
