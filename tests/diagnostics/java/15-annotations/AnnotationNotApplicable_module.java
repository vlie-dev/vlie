//! tests: J15002 module-not-targeted
//! verdict: javac 27.0.1.1 reject h=fcea7f262791d95b compiler.err.annotation.type.not.applicable@14:1
// ===== file: m/q/OnPackage.java =====
package q;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.PACKAGE)
public @interface OnPackage {}
// ===== file: m/module-info.java =====
import q.OnPackage;

@OnPackage
//~^ J15002 module-not-targeted
module m {
    exports q;
}
