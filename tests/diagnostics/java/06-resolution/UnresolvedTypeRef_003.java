//! verdict: javac 27.0.1.1 reject h=1910883cb3f395a9 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:53
class C { boolean f(Object o) { return o instanceof NoSuchType; } }
                                    // ^^^^^^^^^^^^^^^^^^^^^^^ J06007 unknown-type-in-instanceof
