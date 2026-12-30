//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=733792b7555ebe1b compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@27:12 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@29:12
// ===== file: lombok/experimental/ExtensionMethod.java =====
package lombok.experimental;
public @interface ExtensionMethod { Class<?>[] value(); boolean suppressBaseMethods() default true; }
// ===== file: p/Ext.java =====
package p;

public class Ext {
    static String hidden(String s) {
        return s;
    }

    public String inst(String s) {
        return s;
    }
}
// ===== file: p/Uses.java =====
package p;

import lombok.experimental.ExtensionMethod;

// Only a public static method of an extension class serves a call.
@ExtensionMethod(Ext.class)
class Uses {
    void run() {
        "x".hidden();
//~^ J06005 lombok-extension-method-must-be-public-static
        "x".inst();
//~^ J06005 lombok-extension-method-must-be-public-static
    }
}
