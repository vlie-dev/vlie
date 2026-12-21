//! verdict: javac 25.0.5 reject h=47345f626597dcd1 compiler.err.orphaned@2:35
class Foo { void f() { int x = 1; case 2: x = 2; } }
                               // ^^^^ J01076 case-in-block
