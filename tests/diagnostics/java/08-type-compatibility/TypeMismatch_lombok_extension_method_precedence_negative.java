//! tests: J08001 lombok-extension-method-precedence
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b035dcf4d5a927aa
// ===== file: lombok/experimental/ExtensionMethod.java =====
package lombok.experimental;
public @interface ExtensionMethod { Class<?>[] value(); boolean suppressBaseMethods() default true; }
// ===== file: p/Ext.java =====
package p;

public class Ext {
    public static int concat(String s, Object o) {
        return s.length();
    }
}
// ===== file: p/Uses.java =====
package p;

import lombok.experimental.ExtensionMethod;

// By default the extension method wins over String.concat(String), which
// applies more specifically: the call is an int.
@ExtensionMethod(Ext.class)
class Suppressing {
    int run() {
        int n = "x".concat("y");
        return n;
    }
}

// With suppressBaseMethods = false, String's own method serves the call.
@ExtensionMethod(value = Ext.class, suppressBaseMethods = false)
class Keeping {
    String run() {
        String s = "x".concat("y");
        return s;
    }
}
