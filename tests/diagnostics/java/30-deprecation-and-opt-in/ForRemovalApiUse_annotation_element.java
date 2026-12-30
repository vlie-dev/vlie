//! tests: J30001 use-of-an-annotation-element-for-removal
//! verdict: javac 27.0.1.1 accept h=ecf0474e4d6da5e3 compiler.warn.has.been.deprecated.for.removal@18:10 compiler.warn.has.been.deprecated.for.removal@23:10
// An annotation element deprecated for removal is reported where it is
// named, inside a deprecated declaration too.
// ===== file: p/Ann.java =====
package p;

public @interface Ann {
    @Deprecated(forRemoval = true)
    int value() default 0;
}
// ===== file: q/Use.java =====
package q;

import p.Ann;

class Use {
    @Ann(value = 1)
    //~^ J30001 use-of-an-annotation-element-for-removal
    void named() {}

    @Deprecated
    @Ann(1)
    //~^ J30001 use-of-an-annotation-element-for-removal
    void insideDeprecated() {}
}
