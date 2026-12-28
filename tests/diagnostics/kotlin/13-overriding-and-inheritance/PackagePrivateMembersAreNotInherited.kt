//! tests: K13005 invisible-abstract-member
//! tests: K13003 package-private-member
//! verdict: kotlinc 2.4.20 reject h=de3c7dd5ba5b5126 INVISIBLE_ABSTRACT_MEMBER_FROM_SUPER_ERROR@17:1 CANNOT_OVERRIDE_INVISIBLE_MEMBER@26:5
// ===== file: p/Base.java =====
package p;

public abstract class Base {
    abstract void hidden();

    final void locked() {}

    void open() {}
}
// ===== file: q/Use.kt =====
package q

class Concrete : p.Base()
//    ^^^^^^^^ K13005

abstract class Shadows : p.Base() {
    fun locked() {}
    fun open(): Int = 0
}

abstract class Overrides : p.Base() {
    override fun open() {}
//               ^^^^ K13003
}
