//! verdict: javac 25.0.5 reject h=010657ee836ddaec compiler.err.cant.resolve.location(compiler.misc.location.1,kindname.variable)@3:32
class A { int x; }
class B { int f(A a) { return a.missing; } }
                           // ^^^^^^^^^ J06006 missing-field-on-source-type
