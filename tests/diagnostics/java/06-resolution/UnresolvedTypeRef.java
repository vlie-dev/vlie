//! verdict: javac 27.0.1.1 reject h=5ae73cf7633a8b4e compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:40
class C { Object f(Object o) { return (NoSuchType) o; } }
                                   //  ^^^^^^^^^^ J06007 unknown-type-in-cast
