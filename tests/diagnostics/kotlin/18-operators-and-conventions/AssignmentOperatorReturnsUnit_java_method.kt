// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/p/Counter.java =====
package p;

public class Counter {
    public int plusAssign(int n) { return n; }
    public void minusAssign(int n) {}
}

// ===== file: q/Use.kt =====
package q

import p.Counter

fun count(c: Counter) {
    c += 1 //~ K18001 java-method
    //~^ K18005 java-signature
    c -= 1
}
