//! tests: J13017 varargs-dropped
//! tests: J13025 varargs-added
//! xlint: overrides
//! verdict: javac 27.0.1.1 accept h=7b9e6c4a727d8144 compiler.warn.override.varargs.extra(compiler.misc.varargs.override,-)@10:10 compiler.warn.override.varargs.missing(compiler.misc.varargs.override,-)@12:10
class Base {
    void v(String... a) {}
    void w(String[] a) {}
}
class Sub extends Base {
    void v(String[] a) {}
    //~^ J13017 varargs-dropped
    void w(String... a) {}
    //~^ J13025 varargs-added
}
