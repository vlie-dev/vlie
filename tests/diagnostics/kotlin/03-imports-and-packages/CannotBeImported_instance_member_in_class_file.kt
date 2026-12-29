//! verdict: kotlinc 2.4.20 reject h=6ee1298eb89858e5 CANNOT_BE_IMPORTED@12:15
// ===== file: classpath/lib/p/Base.java =====
package p;

public class Base {
    public void instance() {}
}

// ===== file: q/Use.kt =====
package q

import p.Base.instance //~ K03003 instance-member-in-class-file
