//! tests: J06003 single-type-import-shadows-on-demand
//! tests: J06003 own-package-type-shadows-on-demand
//! tests: J06003 clashing-name-never-used
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e26a43e835c0c629
// ===== file: q/String.java =====
package q;
public class String {}
// ===== file: p/Single.java =====
package p;
import q.*;
import q.String;
class Single { Object f(Object o) { return (String) o; } }
// ===== file: q/Own.java =====
package q;
class Own { Object f(Object o) { return (String) o; } }
// ===== file: r/Unused.java =====
package r;
import q.*;
class Unused { Object f(Object o) { return (Integer) o; } }
