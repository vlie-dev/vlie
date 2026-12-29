//! options: --add-modules lib
//! tests: J04002 member-through-class-of-package-exported-to-another-module-from-unnamed
//! verdict: javac 27.0.1.1 reject h=bab9f16969bc6ae9 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.not.exported.to.module.from.unnamed,-)@31:22
// ===== file: modulepath/hid/module-info.java =====
module hid {
    exports hid.internal to lib;
}
// ===== file: modulepath/hid/hid/internal/H.java =====
package hid.internal;

public class H {
    public void m() {}
}
// ===== file: modulepath/lib/module-info.java =====
module lib {
    requires hid;
    exports lib;
}
// ===== file: modulepath/lib/lib/Lib.java =====
package lib;

// Module lib's signature names H, whose package hid exports to lib alone.
public class Lib {
    public static hid.internal.H get() {
        return null;
    }
}
// ===== file: Use.java =====
public class Use {
    void use() {
        lib.Lib.get().m();
        //~^ J04002 member-through-class-of-package-exported-to-another-module-from-unnamed
    }
}
