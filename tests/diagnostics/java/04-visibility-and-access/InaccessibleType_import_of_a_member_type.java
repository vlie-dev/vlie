//! tests: J04006 import-through-a-hidden-class
//! tests: J04006 imported-type-out-of-reach
//! verdict: javac 25.0.5 reject h=1dcd419873b16af1 compiler.err.report.access@28:15 compiler.err.report.access@29:15 compiler.err.report.access@31:13 compiler.err.report.access@38:5 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@39:5 compiler.err.not.def.public.cant.access@46:15 compiler.err.not.def.public.cant.access@48:15 compiler.err.report.access@51:15 compiler.err.report.access@53:15 compiler.err.not.def.public.cant.access@58:5 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@60:5 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@63:5 compiler.err.report.access@65:5 compiler.err.not.def.public.cant.access@69:9 compiler.err.report.access@71:24
// An import may name a member type only when each class it goes through is
// accessible from outside every class: a private one never is, and a
// protected or package-private one only in its own package. One the import
// names is bound all the same and reported at each use, and a class inside
// one is not found.
// ===== file: a/Outer.java =====
package a;

public class Outer {
    static class Mid { public static class Inner {} }
    static class Hidden {}
    private static class Secret { public static class In {} }
    protected static class Shared { public static class In {} }
    public static class Open {}
}
// ===== file: a/Api.java =====
package a;

public interface Api { class Model {} }
// ===== file: a/Own.java =====
package a;

import a.Outer.Hidden;
import a.Outer.Mid.Inner;
import a.Outer.Secret;
import a.Outer.Secret.In;
import a.Outer.Shared;
import a.Own.Self;

class Own {
    private static class Self {}
    Self self;
    Hidden hidden;
    Inner inner;
    Secret secret;
    In in;
    Shared shared;
}
// ===== file: b/Other.java =====
package b;

import a.Api.Model;
import a.Outer.Hidden;
//~^ J04006
import a.Outer.Mid.Inner;
//~^ J04006
import a.Outer.Open;
import a.Outer.Secret.In;
//~^ J04006
import a.Outer.Shared;
//~^ J04006

class Other {
    Model model;
    Hidden hidden;
//  ^ J04006
    Inner inner;
//  ^ J06007
    Open open;
    In in;
//  ^ J06007
    Shared shared;
//  ^ J04006

    void body(Object o) {
        Hidden local = null;
//      ^ J04006
        Object cast = (Shared) o;
//                     ^ J04006
    }
}

class Inheriting extends a.Outer {
    Shared shared;
    class Nested { Shared shared; }
}
