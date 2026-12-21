//! verdict: javac 25.0.5 reject h=b735f6db9a484524 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:40
class C { Object f(Object o) { return (NoSuchType) o; } }
                                   // ^^^^^^^^^^^^^^ J06007 unknown-type-in-cast
