// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: classpath/lib/p/Limits.java =====
package p;

public class Limits {
    public static final int MAX = 1;
    public final int min = 0;
}
// ===== file: Main.kt =====
import p.Limits

fun write(limits: Limits) {
    Limits.MAX = 2 //~ K21002 binary-final-field
    limits.min = 2 //~ K21002 binary-final-field
}
