//! tests: J13010 unresolved-supertype
//! verdict: javac 27.0.1.1 reject h=f3047dff3fe80313 compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@5:1 compiler.err.cant.resolve(-,kindname.class)@5:17
interface A { default void run() {} }
interface B { default void run() {} }
class T extends Missing implements A, B {} //~ J06007
