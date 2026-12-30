//! tests: K04002 private-java-field-multi-bound-receiver
//! verdict: kotlinc 2.4.20 reject h=718aa4d6b7a87416 INVISIBLE_REFERENCE@42:15
// ===== file: p/PrivName.java =====
package p;

public class PrivName {
    private int name = 1;
    public int getName() { return name; }
}
// ===== file: p/PrivOnly.java =====
package p;

public class PrivOnly {
    private int name = 1;
}
// ===== file: q/MultiBound.kt =====
package q

import p.PrivName
import p.PrivOnly

interface HasName {
    val name: String
}

// Across multiple bounds or smart-cast intersection components, an accessible
// Kotlin property wins over an inaccessible Java field (and over a Java getter
// on another bound) for explicit, implicit, and smart-cast reads.
fun <T> readBound(t: T): String where T : PrivName, T : HasName = t.name

fun <T> readBoundNoGetter(t: T): String where T : PrivOnly, T : HasName = t.name

fun <T> T.readImplicitBound(): String where T : PrivName, T : HasName = name

fun readSmartCast(x: Any): String =
    if (x is PrivName && x is HasName) x.name else ""

// Near miss: when no bound has an accessible property or getter, K04002 still
// fires.
interface Empty
fun <T> readOnlyPrivate(t: T) where T : PrivOnly, T : Empty {
    val v = t.name
//            ^^^^ K04002
}
