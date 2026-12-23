//! tests: J13017 varargs-dropped-or-added
//! tests: J13025 varargs-dropped-or-added
//! xlint: overrides
//! verdict: javac 25.0.5 accept h=d41b90cd75d677d6 compiler.warn.override.varargs.extra(compiler.misc.varargs.override,-)@10:10 compiler.warn.override.varargs.missing(compiler.misc.varargs.override,-)@12:10
class Base {
    void v(String... a) {}
    void w(String[] a) {}
}
class Sub extends Base {
    void v(String[] a) {}
    //~^ J13017 varargs-dropped-or-added
    void w(String... a) {}
    //~^ J13025 varargs-dropped-or-added
}
