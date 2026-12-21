//! verdict: javac 25.0.5 reject h=33438cbb960e0a9c compiler.err.cont.outside.loop@2:32
class Foo { void baz() { try { continue; } catch(Exception e) {} } }
                            // ^^^^^^^^^ J19003 no-enclosing-loop
