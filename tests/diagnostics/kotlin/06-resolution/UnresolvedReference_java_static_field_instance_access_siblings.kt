//! tests: K06004 java-static-field-instance-access-siblings
//! verdict: kotlinc 2.4.20 reject h=2dd68bb3d0773fa7 UNRESOLVED_REFERENCE@30:42 UNRESOLVED_REFERENCE@45:19 UNRESOLVED_REFERENCE@47:13
// ===== file: p/Swatch.java =====
package p;

public class Swatch {
    public static final Swatch red = new Swatch();
    public static final Swatch ONLY_STATIC = new Swatch();
    public static final Swatch TAG = new Swatch();
    public static final Swatch action = new Swatch();
    public int getRed() { return 0; }
    public void setRed(int v) {}
    public kotlin.jvm.functions.Function0<Integer> getAction() { return null; }
}
// ===== file: q/Siblings.kt =====
package q

import p.Swatch

val Swatch.TAG: Int get() = 1

// In a subclass, bare and explicit `this` reads select synthetic and extension
// properties ahead of inherited Java static fields; bare reads still fall back
// to an inherited static field when no instance member or extension matches.
class Sub : Swatch() {
    fun readRed(): Int = red
    fun readThisRed(): Int = this.red
    fun readTag(): Int = TAG
    fun readBareStatic(): Swatch? = ONLY_STATIC
    fun readThisStatic(): Swatch? = this.ONLY_STATIC
//                                  ^^^^^^^^^^^^^^^^ K06004
}

// Writes and callable-property invocations on instance receivers select the
// synthetic property accessors rather than the static field.
fun Swatch.writeAndCall(other: Swatch): Int {
    other.red = 1
    red = 2
    val t: Int = other.TAG + TAG
    return other.action() + action() + t
}

// Static-only Java fields are not members of instance receivers.
fun Swatch.staticOnInstance(other: Swatch) {
    val a = other.ONLY_STATIC
//          ^^^^^^^^^^^^^^^^^ K06004
    val b = ONLY_STATIC
//          ^^^^^^^^^^^ K06004
}
