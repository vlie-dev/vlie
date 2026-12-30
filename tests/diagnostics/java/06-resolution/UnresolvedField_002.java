//! verdict: javac 27.0.1.1 reject h=94c27407658296d9 compiler.err.cant.resolve.location(compiler.misc.location.1,kindname.variable)@4:34
class Base { int a; }
class Sub extends Base {}
class C { int f(Sub s) { return s.ghost; } }
                             // ^^^^^^^ J06006 missing-field-through-source-supertype
