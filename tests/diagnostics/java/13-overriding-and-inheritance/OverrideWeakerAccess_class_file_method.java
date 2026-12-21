//! verdict: javac 25.0.5 reject h=3d57cdd374495977 compiler.err.override.weaker.access(compiler.misc.cant.override,-)@3:12 compiler.err.override.weaker.access(compiler.misc.cant.override,-)@7:17 compiler.err.override.weaker.access(compiler.misc.cant.override,-)@11:20
class Label {
    String toString() { return "?"; }
    //~^ J13005 object-method-narrowed
}
class Code {
    private int hashCode() { return 0; }
    //~^ J13005 object-method-narrowed
}
class Copy {
    private Object clone() { return null; }
    //~^ J13005 protected-object-method-narrowed
}
