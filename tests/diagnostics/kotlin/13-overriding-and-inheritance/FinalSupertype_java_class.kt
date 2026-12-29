//! tests: K13016 java-class
//! tests: K13004 java-final-member
// ===== file: j/Sealed.java =====
package j;
public final class Sealed {
}
// ===== file: j/Base.java =====
package j;
public class Base {
    public final String fixed() { return "j"; }
}
// ===== file: k/K.kt =====
package k

import j.Base
import j.Sealed

// A `final` Java class can't be extended, nor a `final` Java method
// overridden.
class FromFinal : Sealed()
               // ^^^^^^ K13016
class FromBase : Base() {
    override fun fixed(): String = "k"
              // ^^^^^ K13004
}
