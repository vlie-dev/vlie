//! release: 25
//! tests: J04006 import-through-a-hidden-class
//! tests: J04006 imported-type-out-of-reach
//! verdict: javac 25.0.5 reject h=225641cc151a60a0 compiler.err.report.access@29:15 compiler.err.report.access@30:15 compiler.err.report.access@32:13 compiler.err.report.access@39:5 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@40:5 compiler.err.not.def.public.cant.access@47:15 compiler.err.not.def.public.cant.access@49:15 compiler.err.report.access@52:15 compiler.err.report.access@54:15 compiler.err.not.def.public.cant.access@59:5 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@61:5 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@64:5 compiler.err.report.access@66:5 compiler.err.not.def.public.cant.access@70:9 compiler.err.report.access@72:24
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
