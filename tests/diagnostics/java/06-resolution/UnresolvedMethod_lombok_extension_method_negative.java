//! tests: J06005 lombok-extension-method-resolves
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b377da7d4efc1b57
// ===== file: lombok/experimental/ExtensionMethod.java =====
package lombok.experimental;
public @interface ExtensionMethod { Class<?>[] value(); boolean suppressBaseMethods() default true; }
// ===== file: p/Ext.java =====
package p;

public class Ext {
    public static String shout(String s) {
        return s.toUpperCase();
    }

    public static int twice(Integer n, int times) {
        return n * times;
    }
}
// ===== file: p/UsesExt.java =====
package p;

import java.util.Arrays;
import lombok.experimental.ExtensionMethod;

@ExtensionMethod({Ext.class, Arrays.class})
class UsesExt {
    String run(Integer n) {
        int[] xs = {3, 1};
        xs.sort();
        return "a".shout().trim() + n.twice(2);
    }
}
