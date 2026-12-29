//! options: --add-modules lib
//! tests: J04002 member-through-a-local-of-a-module-path-signature-from-unnamed
//! verdict: javac 27.0.1.1 reject h=bd45e06c2db57662 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.not.exported.to.module.from.unnamed,-)@34:10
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
        // A named module's signature gives the local H's real type, so the
        // member through the local is an access error, as through the call.
        var h = lib.Lib.get();
        h.m();
        //~^ J04002 member-through-a-local-of-a-module-path-signature-from-unnamed
    }
}
