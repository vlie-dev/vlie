//! tests: J25041 requires-module-deprecated-for-removal
//! varies: other annotations and `open` stand beside `@Deprecated`
//! verdict: javac 27.0.1.1 accept h=59008258649bfd07 compiler.warn.has.been.deprecated.for.removal.module@23:15
// ===== file: m.gone/module-info.java =====
@m.marks.First @Deprecated(forRemoval = true) @m.marks.Second(1)
open module m.gone { requires static m.marks; }
// ===== file: m.kept/module-info.java =====
@m.marks.First module m.kept { requires static m.marks; }
// ===== file: m.marks/module-info.java =====
module m.marks { exports m.marks; }
// ===== file: m.marks/m/marks/First.java =====
package m.marks;

public @interface First {}
// ===== file: m.marks/m/marks/Second.java =====
package m.marks;

public @interface Second {
    int value();
}
// ===== file: m.uses/module-info.java =====
module m.uses {
    requires m.gone;
    //~^ J25041 requires-module-deprecated-for-removal
    requires m.kept;
}
