//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=1723cf1cc2cca2eb compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@26:28
// ===== file: shared/base.config =====
lombok.accessors.fluent = true
// ===== file: p/lombok.config =====
import ../shared/base.config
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

// The imported file's fluent accessors name B's getter `size()`.
class A {
    int run(B b) {
        return b.size() + b.getSize();
//~^ J06005 lombok-config-import-applies
    }
}
