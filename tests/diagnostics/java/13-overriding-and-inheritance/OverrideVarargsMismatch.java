//! tests: J13017 varargs-dropped-or-added
//! xlint: overrides
//! verdict: javac 25.0.5 accept h=3a65f2758615d587 compiler.warn.override.varargs.extra(compiler.misc.varargs.override,-)@9:10 compiler.warn.override.varargs.missing(compiler.misc.varargs.override,-)@11:10
class Base {
    void v(String... a) {}
    void w(String[] a) {}
}
class Sub extends Base {
    void v(String[] a) {}
    //~^ J13017 varargs-dropped-or-added
    void w(String... a) {}
    //~^ J13017 varargs-dropped-or-added
}
