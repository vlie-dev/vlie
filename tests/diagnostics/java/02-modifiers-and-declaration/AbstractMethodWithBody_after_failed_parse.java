//! tests: J02006 after-failed-parse
//! tests: J02007 after-failed-parse
//! tests: J02009 after-failed-parse
//! tests: J02010 after-failed-parse
//! tests: J02016 after-failed-parse
//! tests: J02017 after-failed-parse
//! xlint: strictfp
//! verdict: javac 27.0.1.1 reject h=7c4c955c3f19842d compiler.err.abstract.meth.cant.have.body@12:19 compiler.err.native.meth.cant.have.body@14:17 compiler.err.illegal.combination.of.modifiers@16:24 compiler.err.mod.not.allowed.here@18:19 compiler.err.missing.meth.body.or.decl.abstract@20:10 compiler.warn.strictfp@22:19 compiler.err.illegal.start.of.expr@24:17
// javac checks modifiers against bodies while it enters and attributes the
// class, which it never does once the parse failed.
abstract class Shapes {
    abstract void drawn() {}
//~^ J02006
    native void loaded() {}
//~^ J02007
    public private int both;
//~^ J02009
    volatile void sync() {}
//~^ J02010
    void missing();
//~^ J02016
    strictfp void exact() {}
//~^ J02017
    int x = 1 + ;
//~^ J01008
}
