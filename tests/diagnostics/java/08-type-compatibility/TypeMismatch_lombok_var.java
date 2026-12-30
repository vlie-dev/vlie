//! release: 8
//! compilation: J33005 J33006 J33007
//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=1b57b6b8b644bc7f compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.restricted.type.not.allowed@7:19 compiler.warn.restricted.type.not.allowed@17:13 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@20:13
// ===== file: lombok/var.java =====
package lombok;
public @interface var {}
// ===== file: p/Vars.java =====
package p;

import lombok.var;

// Before Java 10 names `var` as a type, Lombok's `var` is a local whose type
// is its initializer's and which may be assigned again.
class Vars {
    void run() {
        var x = 1;
//~^ J27015
        x = 2;
        x = "s";
//~^ J08001 lombok-var-takes-initializer-type
    }
}
