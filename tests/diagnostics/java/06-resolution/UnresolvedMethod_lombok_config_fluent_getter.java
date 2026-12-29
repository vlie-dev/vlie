//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=29f9e2fee8a3f885 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@24:28
// ===== file: p/lombok.config =====
lombok.accessors.fluent = true
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter {}
// ===== file: p/B.java =====
package p;

@lombok.Getter
class B {
    int size;
}
// ===== file: p/A.java =====
package p;

// The configuration's fluent accessors name B's getter `size()`.
class A {
    int run(B b) {
        return b.size() + b.getSize();
//~^ J06005 lombok-config-renames-the-getter
    }
}
