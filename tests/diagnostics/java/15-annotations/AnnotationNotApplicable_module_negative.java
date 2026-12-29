//! tests: J15002 module-targeted
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b556f8de365d487c
// ===== file: m/q/OnModule.java =====
package q;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.MODULE)
public @interface OnModule {}
// ===== file: m/module-info.java =====
import q.OnModule;

@OnModule
module m {
    exports q;
}
