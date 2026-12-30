//! tests: J03002 package-private-class-as-a-package
//! tests: J03006 single-static-import-from-a-hidden-class
//! tests: J04006 on-demand-or-static-import-through-a-hidden-class
//! verdict: javac 27.0.1.1 reject h=cccaefb13dc655b9 compiler.err.doesnt.exist@37:9 compiler.err.not.def.access.class.intf.cant.access@43:16 compiler.err.not.def.public.cant.access@49:16 compiler.err.report.access@50:22 compiler.err.static.imp.only.classes.and.interfaces@56:1 compiler.err.not.def.public.cant.access@56:16 compiler.err.static.imp.only.classes.and.interfaces@57:1 compiler.err.report.access@57:22 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@59:22 compiler.err.cant.resolve.location(compiler.misc.location,kindname.static)@63:1 compiler.err.cant.resolve.location(compiler.misc.location,kindname.static)@64:1 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@66:26 compiler.err.report.access@70:15 compiler.err.report.access@72:15 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@75:18
// An import on demand and a static one go through classes as a single-type
// import does. A class no other package sees reads as a package there, so
// an import on demand from it finds none. A static import finds a member type
// only when every class of the importing package can use it.
// ===== file: a/Top.java =====
package a;

class Top {
    public static class In { public static class Deep {} }
    public static int count;
}
// ===== file: a/Outer.java =====
package a;

public class Outer {
    private static class Secret { public static int count; public static class In {} }
    protected static class Shared { public static class In {} }
}
// ===== file: a/Own.java =====
package a;

import a.Top.*;
import static a.Top.count;
import a.Outer.Shared.*;
import static a.Outer.Shared;

class Own {
    Shared shared;
}
// ===== file: b/HiddenClass.java =====
package b;

import a.Top.*;

class HiddenClass {}
// ===== file: b/HiddenMember.java =====
package b;

import a.Top.In.Deep;

class HiddenMember {}
// ===== file: b/StaticOnDemand.java =====
package b;

import static a.Top.*;
import static a.Outer.Secret.*;

class StaticOnDemand {}
// ===== file: b/StaticMember.java =====
package b;

import static a.Top.count;
import static a.Outer.Secret.In;

class StaticMember { In in; }
// ===== file: b/StaticMemberType.java =====
package b;

import static a.Outer.Shared;
import static a.Outer.Secret;

class StaticMemberType { Shared shared; }
// ===== file: b/OnDemand.java =====
package b;

import a.Outer.Secret.*;
//~^ J04006
import a.Outer.Shared.*;
//~^ J04006

class OnDemand { In in; }
//               ^ J06007
