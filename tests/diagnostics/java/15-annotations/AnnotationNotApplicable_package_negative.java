//! tests: J15002 package-targeted
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d42ed011023990b9
// ===== file: shapes/OnPackage.java =====
package shapes;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.PACKAGE)
@interface OnPackage {}
// ===== file: shapes/package-info.java =====
@OnPackage
package shapes;
