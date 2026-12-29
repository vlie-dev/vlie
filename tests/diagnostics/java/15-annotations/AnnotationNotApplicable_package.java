//! tests: J15002 package-not-targeted
//! verdict: javac 27.0.1.1 reject h=f1691224f273461d compiler.err.annotation.type.not.applicable@12:1
// ===== file: shapes/OnType.java =====
package shapes;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE)
@interface OnType {}
// ===== file: shapes/package-info.java =====
@OnType
//~^ J15002 package-not-targeted
package shapes;
